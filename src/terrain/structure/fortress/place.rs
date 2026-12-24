use super::*;
use crate::random::XoroshiroRandomSource;

type Draws = WorldgenRandom<XoroshiroRandomSource>;

struct Patch<'a> {
    placement: Option<crate::terrain::structure::PlacementScope>,
    registry: &'a RegistrySnapshot,
    read: &'a dyn Fn(Pos) -> u32,
    chunk: ChunkPos,
    blocks: BTreeMap<Pos, u32>,
    entities: BTreeMap<Pos, TemplateBlockEntity>,
    posts: Vec<Pos>,
    lava: Vec<SpringTick>,
}

impl Patch<'_> {
    fn inside(&self, [x, y, z]: Pos) -> bool {
        x >> 4 == self.chunk.x && z >> 4 == self.chunk.z && (1..256).contains(&y)
    }
    fn get(&self, p: Pos) -> io::Result<u32> {
        let id = self
            .blocks
            .get(&p)
            .copied()
            .unwrap_or_else(|| (self.read)(p));
        if self.registry.block_state(id).is_none() {
            return Err(invalid("unknown fortress terrain state"));
        }
        Ok(id)
    }
    fn set(&mut self, pos: Pos, id: u32) {
        self.set_with_data(pos, id, None);
    }
    fn set_with_data(&mut self, pos: Pos, id: u32, mut data: Option<Compound>) {
        let id = if let Some(mut scope) = self.placement.take() {
            let transformed = scope.block_with_data(|p| self.get(p).unwrap_or(0), pos, id, &mut data);
            for edit in scope.take_block_edits() {
                if self.inside(edit.pos) {
                    self.write(edit.pos, edit.state, edit.data);
                }
            }
            self.placement = Some(scope);
            self.registry
                .block_state(transformed)
                .map_or(id, |_| transformed)
        } else {
            id
        };
        self.write(pos, id, data);
    }
    fn write(&mut self, pos: Pos, id: u32, data: Option<Compound>) {
        let Some(state) = self.registry.block_state(id) else { return };
        self.blocks.insert(pos, id);
        self.entities.remove(&pos);
        if let Some(data) = data
            && self.registry.block_metadata(id).is_some_and(|meta| meta.has_block_entity)
        {
            self.entities.insert(pos, TemplateBlockEntity { pos, block: state.name.clone(), data });
        }
    }
    fn column(&mut self, mut pos: Pos, bricks: u32) -> io::Result<()> {
        while pos[1] > 1 {
            let id = self.get(pos)?;
            let name = self.registry.block_state(id).unwrap().name.as_str();
            if !self.registry.block_metadata(id).unwrap().is_air
                && !matches!(
                    name,
                    "minecraft:lava"
                        | "minecraft:water"
                        | "minecraft:glow_lichen"
                        | "minecraft:seagrass"
                        | "minecraft:tall_seagrass"
                )
            {
                break;
            }
            self.set(pos, bricks);
            pos[1] -= 1;
        }
        Ok(())
    }

    fn chest(&mut self, pos: Pos, catalog: &FortressCatalog, rng: &mut Draws) -> io::Result<()> {
        let [x, y, z] = pos;
        if !self.inside(pos)
            || self.registry.block_state(self.get(pos)?).unwrap().name == "minecraft:chest"
        {
            return Ok(());
        }
        let mut adjacent = [0; 4];
        for (state, [dx, _, dz]) in adjacent.iter_mut().zip(treasure::HORIZONTAL) {
            *state = self.get([x + dx, y, z + dz])?;
        }
        let id = catalog.chests[treasure::chest_facing(self.registry, adjacent)];
        let chest = GeneratedChest {
            pos,
            loot_table: "minecraft:chests/nether_bridge",
            loot_seed: rng.next_long(),
        };
        self.set_with_data(pos, id, Some(chest.to_nbt()));
        Ok(())
    }

    fn filler(&mut self, piece: &Piece, bricks: u32) {
        let mut rng = LegacyRandomSource::new(i64::from(piece.seed));
        let mut strip = |x, y, limit| {
            for z in 0..=rng.next_bounded(limit) {
                let p = piece.world([x, y, z]);
                if self.inside(p) {
                    self.set(p, bricks);
                }
            }
        };
        for x in 0..=4 {
            for y in 3..=4 {
                strip(x, y, 8);
            }
        }
        for x in [0, 4] {
            strip(x, 5, 8);
        }
        for x in 0..=4 {
            strip(x, 2, 5);
        }
        for x in 0..=4 {
            for y in 0..=1 {
                strip(x, y, 3);
            }
        }
    }

    fn place(
        &mut self,
        piece: &Piece,
        catalog: &FortressCatalog,
        rng: &mut Draws,
    ) -> io::Result<()> {
        if piece.kind == Kind::Filler {
            self.filler(piece, catalog.bricks);
            return Ok(());
        }
        for cell in &catalog.geometry[piece.kind as usize] {
            let pos = piece.world(cell.pos);
            if !self.inside(pos) {
                continue;
            }
            match cell.op {
                Op::Column => self.column(pos, catalog.bricks)?,
                Op::Block {
                    states,
                    fence,
                    lava,
                } => {
                    let state = states[piece.face];
                    self.set(pos, state);
                    if fence {
                        self.posts.push(pos);
                    }
                    if lava {
                        // StructurePiece.placeBlock and CastleEntrance both
                        // schedule this tick. ProtoChunkTicks deduplicates it.
                        self.lava.extend([SpringTick::immediate(pos, state); 2]);
                    }
                }
            }
        }
        if piece.chest {
            let x = if piece.kind == Kind::Left { 3 } else { 1 };
            self.chest(piece.world([x, 2, 3]), catalog, rng)?;
        } else if piece.kind == Kind::Throne {
            let pos = piece.world([3, 5, 5]);
            if self.inside(pos) {
                self.set_with_data(
                    pos,
                    catalog.spawner,
                    Some(spawner_nbt(pos, "minecraft:blaze")),
                );
            }
        }
        Ok(())
    }
}

impl FortressStart<'_> {
    pub(in crate::terrain) fn random(&self, chunk: ChunkPos) -> Draws {
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, self.index, self.step);
        rng
    }

    /// Place one referenced chunk. Supply existing block states, including
    /// immediate horizontal neighbors for chest orientation. The saved start
    /// records completed chest and spawner markers across the entire layout.
    pub fn place_chunk(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<FortressSlice> {
        self.place_with(registry, chunk, read, &mut self.random(chunk))
    }

    pub(in crate::terrain) fn place_with(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
        rng: &mut Draws,
    ) -> io::Result<FortressSlice> {
        self.place_transformed(registry, chunk, read, rng, None)
    }

    pub(in crate::terrain) fn source(&self) -> ChunkPos {
        self.source
    }

    pub(in crate::terrain) fn place_transformed(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
        rng: &mut Draws,
        placement: Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<FortressSlice> {
        if !self.intersects(chunk, 0) {
            return Err(invalid("outside fortress references"));
        }
        let mut patch = Patch {
            placement,
            registry,
            read: &read,
            chunk,
            blocks: BTreeMap::new(),
            entities: BTreeMap::new(),
            posts: vec![],
            lava: vec![],
        };
        for piece in &self.pieces {
            let [x, _, z, u, _, v] = piece.bb;
            if (x >> 4..=u >> 4).contains(&chunk.x) && (z >> 4..=v >> 4).contains(&chunk.z) {
                patch.place(piece, self.catalog, rng)?;
            }
        }
        if let Some(mut scope) = patch.placement.take() {
            for edit in scope.replay_final_blocks() {
                if patch.inside(edit.pos) {
                    patch.write(edit.pos, edit.state, edit.data);
                }
            }
        }
        let mut block_entities: Vec<_> = patch.entities.into_values().collect();
        block_entities.sort_by_key(|e| {
            let [x, y, z] = e.pos;
            [y, z, x]
        });
        Ok(FortressSlice {
            template: TemplateSlice {
                source: self.source,
                chunk,
                kind: TemplateKind::Fortress,
                start: self.nbt(true),
                random_draws: rng.count(),
                blocks: patch.blocks.into_iter().collect(),
                block_entities,
                pending_spawns: vec![],
                water_ticks: vec![],
                fluid_ticks: vec![],
                block_ticks: vec![],
            },
            post_processing: patch.posts,
            lava_ticks: patch.lava,
        })
    }
}
