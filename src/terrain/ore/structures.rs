//! Schedule pieces touching the current destination chunk by their
//! original step and registry index before ordinary features of that step.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::TerrainSampler;
use crate::terrain::structure::StructurePlacementEvents;
use crate::terrain::structure::{
    BastionStart, FortressStart, GeneratedStructures, GeneratedTreasure, PlacementScope,
    StructurePlacement, StructurePlan, StructureProfile, SurfacePlacement, VillageStart,
};
use crate::terrain::structure::{
    TemplateKind, TemplateSlice, TempleKind, mineshaft,
    temple::{TempleReplay, column_height},
};

#[derive(Clone, Copy)]
enum Piece {
    Treasure,
    Hut,
    Monument,
    Mansion,
    Mineshaft { mesa: bool },
    Fortress,
    Stronghold,
    Fossil,
    RuinedPortal,
    Temple(TempleKind),
    Template(TemplateKind),
}

pub(super) struct StructurePass<'a> {
    target: ChunkPos,
    plan: &'a StructurePlan<'a>,
    terrain: &'a TerrainSampler,
    pub(super) registry: &'a RegistrySnapshot,
    order: Vec<(i32, i32, Piece)>,
    generated: GeneratedStructures,
    temples: Vec<TempleReplay>,
    monuments: Vec<Arc<crate::terrain::structure::monument::Start>>,
    mansions: Vec<crate::terrain::structure::TemplateStart<'a>>,
    mines: Option<mineshaft::Replay<'a>>,
    templates: Vec<TemplateSlice>,
    portal: Option<crate::terrain::structure::PortalStart<'a>>,
    villages: Vec<VillageStart<'a>>,
    fortresses: Vec<FortressStart<'a>>,
    bastions: Vec<BastionStart<'a>>,
    strongholds: Vec<Arc<crate::terrain::structure::stronghold::Start>>,
}

impl GeneratedStructures {
    fn record_template(&mut self, target: ChunkPos, mut slice: TemplateSlice) -> io::Result<()> {
        use crate::nbt::Tag;
        // StructureTemplate clips the integer anchor. WorldGenRegion.addFreshEntity
        // then writes by floor(Pos), which can be on the other side of a seam
        // after rotation. All nine decoration sources run for this target.
        if !slice.pending_spawns.is_empty() {
            for mut request in std::mem::take(&mut slice.pending_spawns) {
                let data = match request.get("entity") {
                    Some(Tag::Compound(fields)) => fields,
                    _ => &request,
                };
                let Some(Tag::List(pos)) = data.get("Pos") else {
                    slice.pending_spawns.push(request);
                    continue;
                };
                let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = pos.as_slice() else {
                    return Err(invalid("invalid template entity coordinates"));
                };
                let point = [*x, *y, *z].map(|bits| f64::from_bits(bits).floor() as i32);
                let actual = ChunkPos::new(point[0] >> 4, point[2] >> 4);
                if actual != target {
                    continue;
                }
                if slice.chunk == target {
                    slice.pending_spawns.push(request);
                } else {
                    let Some(Tag::IntArray(anchor)) = request.remove("block") else {
                        return Err(invalid("missing template entity anchor"));
                    };
                    if anchor.len() != 3
                        || anchor[1] != point[1]
                        || anchor[0].abs_diff(point[0]) > 1
                        || anchor[2].abs_diff(point[2]) > 1
                    {
                        return Err(invalid("template entity outside anchor"));
                    }
                    request.insert("structure", Tag::String(slice.kind.name().into()));
                    request.insert("anchor", Tag::IntArray(anchor));
                    request.insert("block", Tag::IntArray(point.to_vec()));
                    self.arrivals.push(request);
                }
            }
        }
        if slice.chunk == target {
            self.templates.push(slice);
        }
        Ok(())
    }
}

impl mineshaft::Level for Grid<'_, '_> {
    fn read(&self, pos: [i32; 3]) -> u32 {
        self.state_id(pos)
    }

    fn biome_id(&self, pos: [i32; 3]) -> u32 {
        self.biome(pos) as u32
    }

    fn ocean_floor_y(&mut self, x: i32, z: i32) -> i32 {
        self.ocean_floor(x, z)
    }

    fn write(&mut self, pos: [i32; 3], state: u32, post: bool) {
        if let Some((chunk, cell)) = self.index(pos) {
            self.set(pos, state);
            self.chunks[chunk].clear_update(cell);
            if post {
                self.post_processing.push(pos);
            }
        }
    }
}

impl Grid<'_, '_> {
    fn placement(
        &self,
        events: Option<&StructurePlacementEvents>,
        structure: &'static str,
        start: ChunkPos,
        source: ChunkPos,
    ) -> Option<PlacementScope> {
        PlacementScope::begin(
            events,
            StructurePlacement::natural(
                structure,
                start,
                source,
                self.generation_min,
                self.decorator.min_y + self.decorator.height as i32 - 1,
            ),
        )
    }

    fn surface_structure<T>(
        &mut self,
        placement: Option<PlacementScope>,
        run: impl FnOnce(&mut SurfaceChunk, Option<SurfacePlacement<'_>>) -> io::Result<T>,
    ) -> io::Result<T> {
        let [left, center, right] = {
            let (left, tail) = self.chunks.split_at_mut(self.center);
            let (center, right) = tail.split_at_mut(1);
            [left, center, right]
        };
        let (nw_x, nw_z, width) = (self.nw_x, self.nw_z, self.width);
        let neighbor = |[x, y, z]: [i32; 3]| {
            if !(-64..320).contains(&y) {
                return 0;
            }
            let chunk = ((z >> 4) - nw_z) as usize * width + ((x >> 4) - nw_x) as usize;
            let cell = ((x & 15) + 16 * (z & 15)) as usize * 384 + (y + 64) as usize;
            if chunk < left.len() {
                left[chunk].state(cell)
            } else {
                right[chunk - left.len() - 1].state(cell)
            }
        };
        let edits = std::cell::RefCell::new(Vec::new());
        let result = run(
            center[0].cells_mut(),
            placement.map(|scope| SurfacePlacement {
                scope,
                neighbor: &neighbor,
                edits: &edits,
            }),
        )?;
        self.apply_structure_edits(edits.into_inner());
        Ok(result)
    }

    fn transform_slice(
        &mut self,
        events: Option<&StructurePlacementEvents>,
        source: ChunkPos,
        slice: &mut TemplateSlice,
    ) -> bool {
        if slice.blocks.is_empty() {
            return false;
        }
        let Some(mut scope) = self.placement(events, slice.kind.name(), slice.source, source)
        else {
            return false;
        };
        let mut records: std::collections::BTreeMap<_, _> =
            std::mem::take(&mut slice.block_entities)
                .into_iter().map(|record| (record.pos, record.data)).collect();
        for (pos, state) in &mut slice.blocks {
            let mut data = records.remove(pos);
            let transformed = scope.block_with_data(|p| self.state_id(p), *pos, *state, &mut data);
            self.apply_structure_edits(scope.take_block_edits());
            if (transformed as usize) < self.decorator.states.len() {
                *state = transformed;
            }
            if let Some(data) = data
                && let Some(block) = self.registry.and_then(|registry| registry.block_state(*state))
            {
                slice.block_entities.push(crate::terrain::structure::TemplateBlockEntity {
                    pos: *pos, block: block.name.clone(), data,
                });
            }
            self.village_block(*pos, *state);
        }
        self.apply_structure_edits(scope.replay_final_blocks());
        true
    }

    fn commit_slice(&mut self, slice: &TemplateSlice) {
        for &([x, y, z], id) in &slice.blocks {
            let dy = (y - self.decorator.min_y) as usize;
            // Earlier profiles merge high Nether pieces after decoration.
            if dy < self.decorator.height {
                let index = ((x & 15) + 16 * (z & 15)) as usize * self.decorator.height + dy;
                self.chunks[self.center].write_state(index, id);
                self.chunks[self.center].clear_update(index);
            }
        }
        self.template_ticks(slice);
    }

    fn template_ticks(&mut self, slice: &TemplateSlice) {
        self.fluid_ticks.extend_from_slice(&slice.fluid_ticks);
        self.block_ticks.extend_from_slice(&slice.block_ticks);
    }
}

impl StructurePass<'_> {
    pub(super) fn prepare_templates(
        &mut self,
        grid: &[Arc<CarvedVolume>],
        load: &mut impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
    ) -> io::Result<()> {
        let fossils = self
            .order
            .iter()
            .any(|&(_, _, piece)| matches!(piece, Piece::Template(TemplateKind::NetherFossil)));
        if !fossils
            && !self.order.iter().any(|&(_, _, piece)| {
                matches!(
                    piece,
                    Piece::Template(TemplateKind::ColdRuin | TemplateKind::WarmRuin)
                )
            })
        {
            return Ok(());
        }
        let target = self.target;
        let slot = |p: ChunkPos| {
            let (dx, dz) = (p.x - target.x, p.z - target.z);
            (dx.abs() <= 2 && dz.abs() <= 2)
                .then(|| grid[(dx + 2 + (dz + 2) * 5) as usize].as_ref())
        };
        let mut extra = std::collections::BTreeMap::new();
        // Ruin clusters extend at most three chunks northwest and one
        // southeast. Include any origin touching the 3x3 feature sources.
        // A fossil's actual writes reach one neighboring chunk. Its
        // structure references and density contribution reach two.
        let reach = if fossils { 2 } else { 4 };
        let shape = self.terrain.settings();
        for z in target.z - 2..=target.z + reach {
            for x in target.x - 2..=target.x + reach {
                let source = ChunkPos::new(x, z);
                let start = if fossils {
                    self.plan.nether_fossil_start(self.terrain, source)?
                } else {
                    self.plan.ocean_ruin_start(self.terrain, source)?
                };
                let Some(start) = start else {
                    continue;
                };
                let [nw, se] = start.chunk_bounds();
                if nw.x > target.x + 1
                    || nw.z > target.z + 1
                    || se.x < target.x - 1
                    || se.z < target.z - 1
                {
                    continue;
                }
                for p in start.placement_inputs() {
                    if slot(p).is_none()
                        && let std::collections::btree_map::Entry::Vacant(e) = extra.entry(p)
                    {
                        e.insert(load(p.x, p.z)?);
                    }
                }
                self.templates.extend(start.place_window_transformed(
                    self.registry,
                    |[x, y, z]| {
                        let p = ChunkPos::new(x >> 4, z >> 4);
                        let column = ((x & 15) + 16 * (z & 15)) as usize;
                        slot(p)
                            .or_else(|| extra.get(&p).map(AsRef::as_ref))
                            .and_then(|volume| {
                                let height = volume.cells.states.len() / 256;
                                let dy = (y - shape.min_y) as usize;
                                if dy >= height {
                                    return None;
                                }
                                volume.cells.states.get(column * height + dy)
                            })
                            .copied()
                            .unwrap_or(u32::MAX)
                    },
                    None,
                    |chunk| {
                        if (chunk.x - target.x).abs() > 1 || (chunk.z - target.z).abs() > 1 {
                            return None;
                        }
                        PlacementScope::begin(
                            self.plan.placement_events,
                            StructurePlacement::natural(
                                start.kind().name(),
                                start.source(),
                                chunk,
                                shape.min_y,
                                shape.min_y + shape.height as i32 - 1,
                            ),
                        )
                    },
                )?);
            }
        }
        Ok(())
    }

    fn prepare_cities(&mut self, grid: &Grid<'_, '_>) -> io::Result<()> {
        let target = self.target;
        let stone = self
            .registry
            .default_block_state("minecraft:end_stone")
            .ok_or_else(|| invalid("missing End stone"))?;
        let mut by_destination = std::collections::BTreeMap::<ChunkPos, Vec<TemplateSlice>>::new();
        // getBlockState can cross the shape pass's outer edge by one block.
        // Outside the carved input grid use the seeded End noise column.
        let border = std::cell::RefCell::new(std::collections::BTreeMap::new());
        let read = |[x, y, z]: [i32; 3]| {
            if ((x >> 4) - target.x).abs() <= 2 && ((z >> 4) - target.z).abs() <= 2 {
                return grid.state_id([x, y, z]);
            }
            if !(0..128).contains(&y) {
                return 0;
            }
            let mut cache = border.borrow_mut();
            let column = cache
                .entry((x, z))
                .or_insert_with(|| self.terrain.base_column(x, z));
            if column[y as usize].block == crate::terrain::BaseBlock::EndStone {
                stone
            } else {
                0
            }
        };
        // Nine overlapping source chunks, each with an eight-chunk reference radius.
        for x in target.x - 9..=target.x + 9 {
            for z in target.z - 9..=target.z + 9 {
                let Some(start) = self
                    .plan
                    .end_city_start(self.terrain, ChunkPos::new(x, z))?
                else {
                    continue;
                };
                let [nw, se] = start.chunk_bounds();
                if nw.x > target.x + 1
                    || se.x < target.x - 1
                    || nw.z > target.z + 1
                    || se.z < target.z - 1
                {
                    continue;
                }
                for slice in
                    start.place_window_transformed(self.registry, read, Some(target), |chunk| {
                        ((chunk.x - target.x).abs() <= 1 && (chunk.z - target.z).abs() <= 1)
                            .then(|| {
                                grid.placement(
                                    self.plan.placement_events,
                                    start.kind().name(),
                                    start.source(),
                                    chunk,
                                )
                            })
                            .flatten()
                    })?
                {
                    by_destination.entry(slice.chunk).or_default().push(slice);
                }
            }
        }
        for mut slices in by_destination.into_values() {
            TemplateSlice::order_reference_slices(&mut slices);
            self.templates.extend(slices);
        }
        Ok(())
    }

    pub(super) fn prepare(&mut self, grid: &mut Grid<'_, '_>) -> io::Result<()> {
        if self
            .order
            .iter()
            .any(|(_, _, piece)| matches!(piece, Piece::Template(TemplateKind::EndCity)))
        {
            self.prepare_cities(grid)?;
        }
        if self
            .order
            .iter()
            .any(|(_, _, piece)| matches!(piece, Piece::Fortress))
        {
            // Nether aquifers are disabled. The initial marks all come
            // from MaterialSystem, which scans X, then Z, then descending Y.
            // Preserve that order ahead of fence updates, even when a
            // later piece replaces the fluid at a marked position.
            let target = grid.chunk(self.target.x, self.target.z);
            let cells = grid.chunks[target].cells_mut();
            for x in 0..16 {
                for z in 0..16 {
                    let base = (x + 16 * z) * grid.decorator.height;
                    for y in (0..grid.decorator.noise_height).rev() {
                        if std::mem::take(&mut cells.updates[base + y]) {
                            grid.post_processing.push([
                                self.target.x * 16 + x as i32,
                                y as i32,
                                self.target.z * 16 + z as i32,
                            ]);
                        }
                    }
                }
            }
            let include_bastions = self
                .order
                .iter()
                .any(|(_, _, p)| matches!(p, Piece::Template(TemplateKind::Bastion)));
            // Each of the nine feature sources checks an eight-chunk radius.
            for x in self.target.x - 9..=self.target.x + 9 {
                for z in self.target.z - 9..=self.target.z + 9 {
                    if let Some(start) = self
                        .plan
                        .fortress_start(self.terrain, ChunkPos::new(x, z))?
                        && start.intersects(self.target, 1)
                    {
                        self.fortresses.push(start);
                    } else if include_bastions
                        && let Some(start) =
                            self.plan.bastion_start(self.terrain, ChunkPos::new(x, z))?
                        && start.intersects(self.target, 1)
                    {
                        self.bastions.push(start);
                    }
                }
            }
        }
        // A pyramid reaches one chunk east and south. The carved halo
        // lets separately requested targets agree on its base elevation.
        for &(_, _, piece) in &self.order {
            let Piece::Temple(TempleKind::Desert) = piece else {
                continue;
            };
            for z in 0..grid.chunks.len() / grid.width - 1 {
                for x in 0..grid.width - 1 {
                    let source = ChunkPos::new(grid.nw_x + x as i32, grid.nw_z + z as i32);
                    if let Some(start) =
                        self.plan
                            .temple_start(self.terrain, source, TempleKind::Desert)?
                    {
                        self.temples.push(TempleReplay::new(start, |x, z| {
                            let (index, column) = grid.column(x, z);
                            let start = column * 384;
                            grid.chunks[index]
                                .rposition(start..start + 384, |state| {
                                    self.registry
                                        .block_metadata(state)
                                        .unwrap()
                                        .motion_blocking_no_leaves
                                })
                                .map_or(-64, |i| i as i32 - 63)
                        }));
                    }
                }
            }
        }
        if self.order.iter().any(|&(_, _, piece)| {
            matches!(
                piece,
                Piece::Template(
                    TemplateKind::Igloo | TemplateKind::Shipwreck | TemplateKind::Beached
                )
            )
        }) {
            // A complete shipwreck, including its unrotated height samples,
            // fits in the one-chunk halo of any interior start. Resolve it
            // once here before per-destination decoration mutates that halo.
            for z in 1..grid.chunks.len() / grid.width - 1 {
                for x in 1..grid.width - 1 {
                    let source = ChunkPos::new(grid.nw_x + x as i32, grid.nw_z + z as i32);
                    for start in [
                        self.plan.igloo_start(self.terrain, source)?,
                        self.plan.shipwreck_start(self.terrain, source)?,
                    ]
                    .into_iter()
                    .flatten()
                    {
                        self.templates.extend(start.place_window_transformed(
                            self.registry,
                            |pos| {
                                let (chunk, index) =
                                    grid.index(pos).expect("checked template position");
                                grid.chunks[chunk].state(index)
                            },
                            None,
                            |chunk| {
                                ((chunk.x - self.target.x).abs() <= 1
                                    && (chunk.z - self.target.z).abs() <= 1)
                                    .then(|| {
                                        grid.placement(
                                            self.plan.placement_events,
                                            start.kind().name(),
                                            start.source(),
                                            chunk,
                                        )
                                    })
                                    .flatten()
                            },
                        )?);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn before(
        &mut self,
        cursor: &mut usize,
        step: i32,
        source: ChunkPos,
        grid: &mut Grid<'_, '_>,
    ) -> io::Result<()> {
        while let Some(&(next, _, piece)) = self.order.get(*cursor) {
            if next > step {
                break;
            }
            *cursor += 1;
            match piece {
                Piece::Mineshaft { mesa } => {
                    if let Some(mines) = &mut self.mines {
                        mines.place(
                            grid,
                            self.registry,
                            source,
                            mesa,
                            (source == self.target).then_some(&mut self.generated.templates),
                        );
                    }
                }
                Piece::RuinedPortal => {
                    // Unlike clipped templates, the center chunk runs the whole
                    // portal. It may modify the adjacent destination as well.
                    let Some(portal) = &self.portal else { continue };
                    if source != portal.center_chunk() {
                        continue;
                    }
                    let placement = grid.placement(
                        self.plan.placement_events,
                        portal.kind.name(),
                        portal.source,
                        source,
                    );
                    let mut slice = portal.place_transformed(
                        self.registry,
                        self.target,
                        |p| grid.state_id(p),
                        placement,
                    )?;
                    for &(pos, state) in &slice.blocks {
                        if let Some((chunk, index)) = grid.index(pos) {
                            grid.set(pos, state);
                            grid.chunks[chunk].clear_update(index);
                        }
                    }
                    grid.template_ticks(&slice);
                    slice.blocks.retain(|&([x, _, z], _)| {
                        x >> 4 == self.target.x && z >> 4 == self.target.z
                    });
                    if !slice.blocks.is_empty()
                        || slice.has_portal_reference()
                        || slice.source == self.target
                    {
                        self.generated.templates.push(slice);
                    }
                }
                Piece::Fossil => {
                    // Each intersecting source replays the entire template.
                    // A neighboring pass can change a later support column.
                    let starts = self.plan.nether_fossils_in_chunk(self.terrain, source)?;
                    if starts.is_empty() {
                        continue;
                    }
                    for start in starts {
                        let mut slice =
                            start.replay_fossil(self.registry, source, |p| grid.state_id(p))?;
                        if !grid.transform_slice(self.plan.placement_events, source, &mut slice) {
                            for &(p, id) in &slice.blocks {
                                grid.village_block(p, id);
                            }
                        }
                        grid.template_ticks(&slice);
                        if source == self.target {
                            slice
                                .blocks
                                .retain(|&([x, _, z], _)| x >> 4 == source.x && z >> 4 == source.z);
                            self.generated.templates.push(slice);
                        }
                    }
                }
                Piece::Stronghold => {
                    use crate::terrain::structure::stronghold::Start;
                    let mut starts = self
                        .strongholds
                        .iter()
                        .map(Arc::as_ref)
                        .filter(|s| s.intersects(source, 0))
                        .collect::<Vec<_>>();
                    if starts.is_empty() {
                        continue;
                    }
                    Start::order(&mut starts);
                    let mut rng = starts[0].random(source);
                    for start in starts {
                        let placement = grid.placement(
                            self.plan.placement_events,
                            TemplateKind::Stronghold.name(),
                            start.source(),
                            source,
                        );
                        let slice = start.place_transformed(
                            self.registry,
                            source,
                            |p| grid.state_id(p),
                            &mut rng,
                            placement,
                        )?;
                        for &(p, id) in &slice.template.blocks {
                            grid.set(p, id);
                            let [x, y, z] = p;
                            let dy = (y - grid.decorator.min_y) as usize;
                            let index =
                                ((x & 15) + 16 * (z & 15)) as usize * grid.decorator.height + dy;
                            grid.chunks[grid.center].clear_update(index);
                        }
                        grid.post_processing.extend(slice.posts);
                        grid.fluid_ticks.extend(slice.fluids);
                        if source == self.target {
                            self.generated.templates.push(slice.template);
                        }
                    }
                }
                Piece::Fortress => {
                    let mut starts = self
                        .fortresses
                        .iter()
                        .filter(|s| s.intersects(source, 0))
                        .collect::<Vec<_>>();
                    if starts.is_empty() {
                        continue;
                    }
                    FortressStart::order(&mut starts);
                    // The feature stream is shared by all references to this
                    // structure type within one destination chunk.
                    let mut rng = starts[0].random(source);
                    for start in starts {
                        let placement = grid.placement(
                            self.plan.placement_events,
                            TemplateKind::Fortress.name(),
                            start.source(),
                            source,
                        );
                        let slice = start.place_transformed(
                            self.registry,
                            source,
                            |p| grid.state_id(p),
                            &mut rng,
                            placement,
                        )?;
                        let cells = grid.chunks[grid.center].cells_mut();
                        for &([x, y, z], id) in &slice.template.blocks {
                            let index = ((x & 15) + 16 * (z & 15)) as usize * grid.decorator.height
                                + y as usize;
                            cells.states[index] = id;
                            cells.updates[index] = false;
                        }
                        grid.post_processing.extend(slice.post_processing);
                        grid.fluid_ticks.extend(slice.lava_ticks);
                        if source == self.target {
                            self.generated.templates.push(slice.template);
                        }
                    }
                }
                Piece::Treasure => {
                    let Some(start) = self.plan.buried_treasure_start(self.terrain, source)? else {
                        continue;
                    };
                    let placement = grid.placement(
                        self.plan.placement_events,
                        "minecraft:buried_treasure",
                        start.source(),
                        source,
                    );
                    let generated = grid.surface_structure(placement, |cells, placement| {
                        start.place_transformed(cells, self.registry, placement)
                    })?;
                    if source == self.target {
                        self.generated.treasure = Some(generated);
                    }
                }
                Piece::Temple(kind) => {
                    if kind == TempleKind::Jungle {
                        let Some(start) = self.plan.temple_start(self.terrain, source, kind)?
                        else {
                            continue;
                        };
                        self.temples.push(TempleReplay::new(start, |x, z| {
                            column_height(self.registry, grid.chunks[grid.center].cells_mut(), x, z)
                        }));
                    }
                    let mut touched = false;
                    let catalog = self
                        .plan
                        .temples
                        .ok_or_else(|| invalid("missing temple geometry"))?;
                    for replay in self.temples.iter_mut().filter(|t| t.touches(kind, source)) {
                        let placement = grid.placement(
                            self.plan.placement_events,
                            kind.name(),
                            replay.source(),
                            source,
                        );
                        let slice = grid.surface_structure(placement, |cells, placement| {
                            replay.apply(catalog, self.registry, source, cells, placement)
                        })?;
                        if source == self.target {
                            self.generated.temples.push(slice);
                        }
                        touched = true;
                    }
                    if !touched {
                        continue;
                    }
                }
                Piece::Template(
                    kind @ (TemplateKind::Village(_)
                    | TemplateKind::Camp(_)
                    | TemplateKind::TrialChambers
                    | TemplateKind::TrailRuins
                    | TemplateKind::Outpost
                    | TemplateKind::AncientCity),
                ) => {
                    let mut starts = self
                        .villages
                        .iter()
                        .filter(|s| s.kind == kind && s.intersects(source, 0))
                        .collect::<Vec<_>>();
                    if starts.is_empty() {
                        continue;
                    }
                    VillageStart::order(&mut starts);
                    let mut rng = starts[0].random(source);
                    for start in starts {
                        // FeaturePoolElement writes into the same live grid
                        // that the next template's processors will sample.
                        grid.structure_placement = grid.placement(
                            self.plan.placement_events,
                            start.kind.name(),
                            start.source,
                            source,
                        );
                        let result = start.place_with(self.registry, source, &mut rng, grid);
                        if let Some(mut scope) = grid.structure_placement.take() {
                            grid.apply_structure_edits(scope.replay_final_blocks());
                        }
                        let slice = result?;
                        grid.template_ticks(&slice);
                        self.generated.record_template(self.target, slice)?;
                    }
                }
                Piece::Template(TemplateKind::Bastion) => {
                    let mut starts = self
                        .bastions
                        .iter()
                        .filter(|start| start.intersects(source, 0))
                        .collect::<Vec<_>>();
                    if starts.is_empty() {
                        continue;
                    }
                    BastionStart::order(&mut starts);
                    let mut rng = starts[0].random(source);
                    for start in starts {
                        let placement = grid.placement(
                            self.plan.placement_events,
                            TemplateKind::Bastion.name(),
                            start.source(),
                            source,
                        );
                        let slice = start.place_transformed(
                            self.registry,
                            source,
                            &mut rng,
                            |p| grid.state_id(p),
                            placement,
                        )?;
                        grid.commit_slice(&slice);
                        self.generated.record_template(self.target, slice)?;
                    }
                }
                Piece::Template(kind) => {
                    let mut touched = false;
                    while let Some(i) = self
                        .templates
                        .iter()
                        .position(|s| s.kind == kind && s.chunk == source)
                    {
                        let mut slice = self.templates.remove(i);
                        if kind == TemplateKind::NetherFossil {
                            if !grid.transform_slice(self.plan.placement_events, source, &mut slice)
                            {
                                grid.commit_slice(&slice);
                            } else {
                                grid.template_ticks(&slice);
                            }
                        } else {
                            grid.commit_slice(&slice);
                        }
                        self.generated.record_template(self.target, slice)?;
                        touched = true;
                    }
                    if !touched {
                        continue;
                    }
                }
                Piece::Mansion => {
                    for start in &self.mansions {
                        let [nw, se] = start.chunk_bounds();
                        if source.x < nw.x || source.x > se.x || source.z < nw.z || source.z > se.z
                        {
                            continue;
                        }
                        let placement = grid.placement(
                            self.plan.placement_events,
                            start.kind().name(),
                            start.source(),
                            source,
                        );
                        let slice = start.place_mansion_transformed(
                            self.registry,
                            source,
                            |p| grid.state_id(p),
                            placement,
                        )?;
                        for &(pos, id) in &slice.blocks {
                            if let Some((chunk, index)) = grid.index(pos) {
                                grid.set(pos, id);
                                grid.chunks[chunk].clear_update(index);
                            }
                        }
                        grid.template_ticks(&slice);
                        if source == self.target {
                            self.generated.templates.push(slice);
                        }
                    }
                }
                Piece::Monument => {
                    for start in &self.monuments {
                        if !start.intersects(source) {
                            continue;
                        }
                        let placement = grid.placement(
                            self.plan.placement_events,
                            "minecraft:monument",
                            start.source(),
                            source,
                        );
                        let mut ticks = Vec::new();
                        let slice = grid.surface_structure(placement, |cells, placement| {
                            start.place_transformed(
                                cells,
                                self.registry,
                                source,
                                &mut ticks,
                                placement,
                            )
                        })?;
                        grid.fluid_ticks.extend(ticks);
                        if source == self.target {
                            self.generated.templates.push(slice);
                        }
                    }
                }
                Piece::Hut => {
                    let Some(start) = self.plan.swamp_hut_start(self.terrain, source)? else {
                        continue;
                    };
                    let placement = grid.placement(
                        self.plan.placement_events,
                        "minecraft:swamp_hut",
                        start.source(),
                        source,
                    );
                    let generated = grid.surface_structure(placement, |cells, placement| {
                        start.place_transformed(cells, self.registry, placement)
                    })?;
                    grid.post_processing
                        .extend_from_slice(&generated.post_processing);
                    if source == self.target {
                        self.generated.swamp_hut = Some(generated);
                    }
                }
            }
            grid.floor[grid.center].fill(i16::MIN);
            for top in &grid.plant_tops[grid.center] {
                top.set([-1; 3]);
            }
        }
        Ok(())
    }
}

type StructureTarget = (DecoratedVolume, Vec<GeneratedNest>, GeneratedStructures);

impl TerrainDecorator {
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep rectangular structure replay inputs explicit alongside decorate_structure_target"
    )]
    pub(crate) fn decorate_structure_rect(
        &self,
        nw: ChunkPos,
        size: [usize; 2],
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        plan: &StructurePlan<'_>,
        terrain: &TerrainSampler,
        registry: &RegistrySnapshot,
        profile: StructureProfile,
    ) -> io::Result<Vec<StructureTarget>> {
        OreDecorator::replay_rect(nw, size, load, |target, load| {
            self.decorate_structure_target(target, load, plan, terrain, registry, profile)
        })
    }

    /// Replay each source's structural changes in step order. The result
    /// retains just this target's starts, block entities and spawn requests.
    pub fn decorate_structure_target(
        &self,
        target: ChunkPos,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        plan: &StructurePlan<'_>,
        terrain: &TerrainSampler,
        registry: &RegistrySnapshot,
        profile: StructureProfile,
    ) -> io::Result<(DecoratedVolume, Vec<GeneratedNest>, GeneratedStructures)> {
        if !plan.uses(terrain)
            || self.0.seed != terrain.seed()
            || self.0.min_y != terrain.settings().min_y
            || self.0.noise_height != terrain.settings().height
        {
            return Err(invalid("incompatible structure decorator"));
        }
        let mut order = vec![];
        for (name, piece) in [
            ("minecraft:buried_treasures", Piece::Treasure),
            ("minecraft:swamp_huts", Piece::Hut),
            (
                "minecraft:jungle_temples",
                Piece::Temple(TempleKind::Jungle),
            ),
            (
                "minecraft:desert_pyramids",
                Piece::Temple(TempleKind::Desert),
            ),
        ] {
            if matches!(piece, Piece::Hut) && profile == StructureProfile::Treasure {
                continue;
            }
            if matches!(piece, Piece::Temple(_))
                && !matches!(
                    profile,
                    StructureProfile::Temples
                        | StructureProfile::Templates
                        | StructureProfile::Ruins
                        | StructureProfile::Fossils
                )
            {
                continue;
            }
            if let Some(set) = plan.set(name) {
                if matches!(piece, Piece::Temple(_)) && plan.temples.is_none() {
                    return Err(invalid("missing temple geometry"));
                }
                let [entry] = set.entries.as_slice() else {
                    return Err(invalid("unsupported multi-entry structure"));
                };
                order.push((entry.step, entry.index, piece));
            }
        }
        if matches!(
            profile,
            StructureProfile::Templates | StructureProfile::Ruins | StructureProfile::Fossils
        ) {
            for key in [
                "minecraft:igloos",
                "minecraft:shipwrecks",
                "minecraft:ocean_ruins",
            ] {
                if key == "minecraft:ocean_ruins" && profile == StructureProfile::Templates {
                    continue;
                }
                let Some(set) = plan.set(key) else { continue };
                if key == "minecraft:ocean_ruins" && plan.ruins.is_none() {
                    return Err(invalid("missing ocean ruin templates"));
                }
                if plan.templates.is_none() {
                    return Err(invalid("missing structure templates"));
                }
                for entry in &set.entries {
                    let kind = match entry.name.as_str() {
                        "minecraft:igloo" => TemplateKind::Igloo,
                        "minecraft:shipwreck" => TemplateKind::Shipwreck,
                        "minecraft:shipwreck_beached" => TemplateKind::Beached,
                        "minecraft:ocean_ruin_cold" => TemplateKind::ColdRuin,
                        "minecraft:ocean_ruin_warm" => TemplateKind::WarmRuin,
                        _ => return Err(invalid("unsupported structure template")),
                    };
                    order.push((entry.step, entry.index, Piece::Template(kind)));
                }
            }
        }
        if matches!(
            profile,
            StructureProfile::Fossils | StructureProfile::Fortresses | StructureProfile::Bastions
        ) && let Some(set) = plan.set("minecraft:nether_fossils")
        {
            let [entry] = set.entries.as_slice() else {
                return Err(invalid("invalid Nether fossil set"));
            };
            if plan.fossils.is_none() {
                return Err(invalid("missing Nether fossil templates"));
            }
            order.push((
                entry.step,
                entry.index,
                if matches!(
                    profile,
                    StructureProfile::Fortresses | StructureProfile::Bastions
                ) {
                    Piece::Fossil
                } else {
                    Piece::Template(TemplateKind::NetherFossil)
                },
            ));
        }
        if matches!(
            profile,
            StructureProfile::Fortresses | StructureProfile::Bastions
        ) {
            let entry = plan
                .set("minecraft:nether_complexes")
                .and_then(|s| {
                    s.entries
                        .iter()
                        .find(|e| e.name == TemplateKind::Fortress.name())
                })
                .ok_or_else(|| invalid("missing fortress set"))?;
            if plan.fortresses.is_none() || self.0.height != 256 {
                return Err(invalid("fortresses require geometry and full build height"));
            }
            order.push((entry.step, entry.index, Piece::Fortress));
            if profile == StructureProfile::Bastions {
                let entry = plan
                    .set("minecraft:nether_complexes")
                    .and_then(|s| {
                        s.entries
                            .iter()
                            .find(|e| e.name == TemplateKind::Bastion.name())
                    })
                    .ok_or_else(|| invalid("missing bastion entry"))?;
                if plan.bastions.is_none() {
                    return Err(invalid("missing bastion templates"));
                }
                order.push((
                    entry.step,
                    entry.index,
                    Piece::Template(TemplateKind::Bastion),
                ));
            }
        }
        if profile == StructureProfile::EndCities {
            let Some(set) = plan.set("minecraft:end_cities") else {
                return Err(invalid("missing End city set"));
            };
            let [entry] = set.entries.as_slice() else {
                return Err(invalid("invalid End city set"));
            };
            if plan.cities.is_none() || self.0.height != 256 {
                return Err(invalid(
                    "End cities require templates and full build height",
                ));
            }
            order.push((
                entry.step,
                entry.index,
                Piece::Template(TemplateKind::EndCity),
            ));
        }
        let portal = plan.portal_near(terrain, target)?;
        if let Some(start) = &portal {
            order.push((start.step, start.index, Piece::RuinedPortal));
        }
        let villages = plan.pools_near(terrain, target, 1)?;
        for name in [
            "minecraft:villages",
            "minecraft:abandoned_camp",
            "minecraft:trial_chambers",
            "minecraft:pillager_outposts",
            "minecraft:ancient_cities",
            "minecraft:trail_ruins",
        ] {
            if let Some(set) = plan.set(name) {
                for entry in &set.entries {
                    if let Some(start) = villages.iter().find(|v| v.kind.name() == entry.name) {
                        order.push((entry.step, entry.index, Piece::Template(start.kind)));
                    }
                }
            }
        }
        let mines = plan.mine_replay(terrain, target)?;
        if let Some(mines) = &mines {
            for mesa in [false, true] {
                if let Some((step, index)) = mines.order(mesa) {
                    order.push((step, index, Piece::Mineshaft { mesa }));
                }
            }
        }
        let mansions = plan.mansions_near(terrain, target)?;
        if let Some(start) = mansions.first() {
            let (step, index) = start.order();
            order.push((step, index, Piece::Mansion));
        }
        let monuments = plan.monuments_near(terrain, target)?;
        if let Some(start) = monuments.first() {
            order.push((start.step, start.index, Piece::Monument));
        }
        let strongholds = plan.stronghold_starts(target);
        if !strongholds.is_empty()
            && let Some(entry) = plan
                .set("minecraft:strongholds")
                .and_then(|s| s.entries.iter().find(|e| e.name == "minecraft:stronghold"))
        {
            order.push((entry.step, entry.index, Piece::Stronghold));
        }
        if order.is_empty() {
            let (volume, nests) = self.0.replay_target(
                target.x,
                target.z,
                load,
                Some(DecorationContext {
                    registry,
                    terrain,
                    structures: None,
                }),
            )?;
            return Ok((volume, nests, GeneratedStructures::default()));
        }
        let mut pass = StructurePass {
            target,
            plan,
            terrain,
            registry,
            order,
            generated: GeneratedStructures::default(),
            temples: vec![],
            monuments,
            mansions,
            mines,
            templates: vec![],
            portal,
            fortresses: vec![],
            bastions: vec![],
            villages,
            strongholds,
        };
        pass.order.sort_by_key(|&(step, index, _)| (step, index));
        let (mut volume, nests) = self.0.replay_target(
            target.x,
            target.z,
            load,
            Some(DecorationContext {
                registry,
                terrain,
                structures: Some(&mut pass),
            }),
        )?;
        let mut generated = pass.generated;
        if let Some(start) = &pass.portal
            && start.source == target
            && !generated.templates.iter().any(|s| s.kind == start.kind)
        {
            // A mirrored template can have its center outside the replay
            // window. Its initial chunk must still save the start.
            generated.templates.push(start.slice(target));
        }
        if matches!(profile, StructureProfile::Fossils)
            && terrain.preset() == crate::climate::BiomePreset::Nether
        {
            let first = generated
                .templates
                .partition_point(|s| s.kind != TemplateKind::NetherFossil);
            TemplateSlice::order_reference_slices(&mut generated.templates[first..]);
        }
        // Nether has 128 noise layers but 256 writable block layers. A
        // high fossil can cross the noise ceiling by part of a section.
        if self.0.height == 128
            && generated
                .templates
                .iter()
                .flat_map(|p| &p.blocks)
                .any(|([_, y, _], _)| *y >= 128)
        {
            let cells = &mut volume.volume.cells;
            let air = registry
                .default_block_state("minecraft:air")
                .ok_or_else(|| invalid("missing air"))?;
            let mut expanded = SurfaceChunk {
                states: vec![air; 144 * 256],
                updates: vec![false; 144 * 256],
            };
            for i in 0..256 {
                expanded.states[144 * i..144 * i + 128]
                    .copy_from_slice(&cells.states[128 * i..128 * i + 128]);
                expanded.updates[144 * i..144 * i + 128]
                    .copy_from_slice(&cells.updates[128 * i..128 * i + 128]);
            }
            for &([x, y, z], id) in generated.templates.iter().flat_map(|p| &p.blocks) {
                if y >= 128 {
                    let index = ((x & 15) + 16 * (z & 15)) as usize * 144 + y as usize;
                    expanded.states[index] = id;
                }
            }
            *cells = expanded;
        }
        // Later placements may overwrite earlier block entities.
        let matches = |[x, y, z]: [i32; 3], name: &str| {
            let index = ((x & 15) + (z & 15) * 16) as usize
                * (volume.volume.cells.states.len() / 256)
                + (y - self.0.min_y) as usize;
            registry
                .block_state(volume.volume.cells.states[index])
                .is_some_and(|s| s.name == name)
        };
        if let Some(piece) = &mut generated.treasure {
            piece
                .chest
                .take_if(|chest| !matches(chest.pos, "minecraft:chest"));
        }
        for piece in &mut generated.temples {
            piece.containers.retain(|c| matches(c.pos, c.block_name()));
        }
        for piece in &mut generated.templates {
            piece.block_entities.retain(|e| matches(e.pos, &e.block));
        }
        // Surface pieces can replace an earlier room from this source
        // or its neighbors without going through Grid::set. The piece's
        // own chest tag takes precedence when both blocks are chests.
        volume.room_entities.retain(|entry| {
            let [x, _, z] = entry.pos;
            ChunkPos::new(x >> 4, z >> 4) == target
                && matches(entry.pos, &entry.block)
                && generated
                    .treasure
                    .as_ref()
                    .and_then(|p| p.chest.as_ref())
                    .is_none_or(|chest| chest.pos != entry.pos)
                && !generated
                    .temples
                    .iter()
                    .flat_map(|p| &p.containers)
                    .any(|c| c.pos == entry.pos)
                && !generated
                    .templates
                    .iter()
                    .flat_map(|p| &p.block_entities)
                    .any(|e| e.pos == entry.pos)
        });
        Ok((volume, nests, generated))
    }

    /// Treasure-only structural pass for the default preview stage.
    pub fn decorate_treasure_target(
        &self,
        target: ChunkPos,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        plan: &StructurePlan<'_>,
        terrain: &TerrainSampler,
        registry: &RegistrySnapshot,
    ) -> io::Result<(
        DecoratedVolume,
        Vec<GeneratedNest>,
        Option<GeneratedTreasure>,
    )> {
        let (volume, nests, data) = self.decorate_structure_target(
            target,
            load,
            plan,
            terrain,
            registry,
            StructureProfile::Treasure,
        )?;
        Ok((volume, nests, data.treasure))
    }
}
