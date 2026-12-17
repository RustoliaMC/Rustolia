//! Test-only serial placement. No production source selection or feature plan.
use super::*;

// A different structure family could require cross-column template arrivals,
// intact neighboring terrain during preparation, or destination-specific metadata.
// Check all origins visited by the usual 5x5 preparation around each receiver.
fn check_other_starts(
    plan: &StructurePlan<'_>,
    terrain: &TerrainSampler,
    center: ChunkPos,
) -> io::Result<()> {
    for z in -4..=6 {
        for x in -4..=6 {
            let at = ChunkPos::new(center.x + x, center.z + z);
            if let Some(ruin) = plan.ocean_ruin_start(terrain, at)? {
                let [nw, se] = ruin.chunk_bounds();
                if nw.x <= center.x + 3
                    && nw.z <= center.z + 3
                    && se.x >= center.x - 3
                    && se.z >= center.z - 3
                {
                    return Err(io::Error::other(format!("ocean ruin near {at:?}")));
                }
            }
            if x > 3 || z > 3 {
                continue;
            }
            if plan
                .temple_start(terrain, at, TempleKind::Desert)?
                .is_some()
            {
                return Err(io::Error::other(format!("desert pyramid near {at:?}")));
            }
            if x < -3 || z < -3 {
                continue;
            }
            if plan.buried_treasure_start(terrain, at)?.is_some()
                || plan.swamp_hut_start(terrain, at)?.is_some()
                || plan
                    .temple_start(terrain, at, TempleKind::Jungle)?
                    .is_some()
                || plan.igloo_start(terrain, at)?.is_some()
                || plan.shipwreck_start(terrain, at)?.is_some()
                || plan.portal_near(terrain, at)?.is_some()
                || !plan.mineshafts_near(terrain, at)?.is_empty()
                || !plan.mansions_near(terrain, at)?.is_empty()
                || !plan.monuments_near(terrain, at)?.is_empty()
                || !plan.stronghold_starts(at).is_empty()
            {
                return Err(io::Error::other(format!(
                    "unsupported structure near {at:?}"
                )));
            }
        }
    }
    Ok(())
}

fn chamber_pass<'a>(
    center: ChunkPos,
    plan: &'a StructurePlan<'a>,
    terrain: &'a TerrainSampler,
    registry: &'a RegistrySnapshot,
) -> io::Result<StructurePass<'a>> {
    assert!(plan.uses(terrain));
    check_other_starts(plan, terrain, center)?;
    let villages = plan.pools_near(terrain, center, 3)?;
    let kind = TemplateKind::TrialChambers;
    let [trial] = villages.as_slice() else {
        return Err(invalid("expected exactly one trial chamber start"));
    };
    if trial.kind != kind || trial.source != center || !trial.chamber_local() {
        return Err(invalid(
            "expected a chamber with no template residents or feature elements",
        ));
    }
    let entry = plan
        .set("minecraft:trial_chambers")
        .and_then(|set| set.entries.iter().find(|entry| entry.name == kind.name()))
        .ok_or_else(|| invalid("missing trial chamber structure slot"))?;
    Ok(StructurePass {
        target: center,
        plan,
        terrain,
        registry,
        order: vec![(entry.step, entry.index, Piece::Template(kind))],
        generated: GeneratedStructures::default(),
        temples: vec![],
        monuments: vec![],
        mansions: vec![],
        mines: None,
        templates: vec![],
        portal: None,
        fortresses: vec![],
        villages,
        strongholds: vec![],
    })
}

// Keep the normal final block-entity checks for the trial chamber.
// A later feature from a neighboring source can have replaced the block.
fn finish(
    mut column: DecoratedVolume,
    nests: Vec<GeneratedNest>,
    mut data: GeneratedStructures,
    registry: &RegistrySnapshot,
) -> StructureTarget {
    let matches = |[x, y, z]: [i32; 3], name: &str| {
        let index = (((x & 15) + 16 * (z & 15)) * 384 + y + 64) as usize;
        registry
            .block_state(column.volume.cells.states[index])
            .is_some_and(|s| s.name == name)
    };
    for piece in &mut data.templates {
        piece.block_entities.retain(|e| matches(e.pos, &e.block));
    }
    column.room_entities.retain(|e| {
        matches(e.pos, &e.block)
            && !data
                .templates
                .iter()
                .flat_map(|s| &s.block_entities)
                .any(|b| b.pos == e.pos)
    });
    (column, nests, data)
}

impl TerrainDecorator {
    pub(crate) fn replay_chamber_order(
        &self,
        sources: &[ChunkPos],
        mut load: impl FnMut(ChunkPos) -> io::Result<(Arc<CarvedVolume>, GenerationFloor)>,
        plan: &StructurePlan<'_>,
        terrain: &TerrainSampler,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<(ChunkPos, StructureTarget)>> {
        let center = ChunkPos::new(1022, 1029);
        let nw = ChunkPos::new(center.x - 4, center.z - 4);
        let pos = |n: usize| ChunkPos::new(nw.x + (n % 9) as i32, nw.z + (n / 9) as i32);
        let slot = |p: ChunkPos| {
            let (x, z) = (p.x - nw.x, p.z - nw.z);
            assert!((0..9).contains(&x) && (0..9).contains(&z));
            (x + 9 * z) as usize
        };
        assert_eq!(
            (
                self.0.seed,
                self.0.min_y,
                self.0.height,
                self.0.noise_height
            ),
            (12345, -64, 384, 384)
        );
        assert_eq!(terrain.seed(), self.0.seed);
        assert_eq!(sources.len(), 49);
        let mut pass = chamber_pass(center, plan, terrain, registry)?;
        let mut volumes = Vec::with_capacity(81);
        let mut floors = Vec::with_capacity(81);
        for i in 0..81 {
            let (column, floor) = load(pos(i))?;
            self.0.validate(&column.cells, &column.biomes)?;
            assert_eq!(column.biomes.len(), 24);
            volumes.push(Arc::unwrap_or_clone(column));
            floors.push(floor);
        }
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let mut grid = Grid::new(
            &self.0,
            nw,
            9,
            &mut chunks,
            Some(registry),
            Some(terrain),
            &floors,
        );
        pass.prepare(&mut grid)?;
        let mut structures = std::collections::HashMap::new();
        for &at in sources {
            grid.center = slot(at);
            assert!((1..8).contains(&(grid.center % 9)) && (1..8).contains(&(grid.center / 9)));
            pass.target = at;
            grid.source(at.x, at.z, Some(&mut pass), None)?;
            let data = std::mem::take(&mut pass.generated);
            assert!(data.arrivals.is_empty());
            // Both observed traces have precisely this reference in all 49 columns.
            let [slice] = data.templates.as_slice() else {
                return Err(io::Error::other(format!(
                    "unexpected trial references at {at:?}"
                )));
            };
            assert_eq!(slice.kind, TemplateKind::TrialChambers);
            assert_eq!((slice.chunk, slice.source), (at, center));
            assert!(slice.pending_spawns.is_empty());
            assert!(structures.insert(at, data).is_none());
        }
        let report = grid.report();
        let mut effects: [DecorationReport; 81] =
            std::array::from_fn(|_| DecorationReport::default());
        let index = |[x, _, z]: [i32; 3]| slot(ChunkPos::new(x >> 4, z >> 4));
        assert!(report.gateways.is_empty() && report.crystals.is_empty());
        for e in report.nests {
            effects[index(e.pos)].nests.push(e);
        }
        for e in report.room_entities {
            effects[index(e.pos)].room_entities.push(e);
        }
        for e in report.block_ticks {
            effects[index(e.pos)].block_ticks.push(e);
        }
        for e in report.fluid_ticks {
            effects[index(e.pos)].fluid_ticks.push(e);
        }
        for at in report.post_processing {
            effects[index(at)].post_processing.push(at);
        }
        let mut out = Vec::with_capacity(25);
        for (i, (volume, mut report)) in volumes.into_iter().zip(effects).enumerate() {
            if !(2..=6).contains(&(i % 9)) || !(2..=6).contains(&(i / 9)) {
                continue;
            }
            let at = pos(i);
            let nests = std::mem::take(&mut report.nests);
            let column = DecoratedVolume::target(volume, report, at.x, at.z);
            let data = structures.remove(&at).expect("all 25 destinations visited");
            out.push((at, finish(column, nests, data, registry)));
        }
        Ok(out)
    }
}
