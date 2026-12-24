//! MineshaftPieces.postProcess operates per writable chunk, in reference
//! order. Earlier writes affect both support and ocean-floor queries.
use super::*;
use crate::random::XoroshiroRandomSource;
use crate::registry::BlockMetadata;
use crate::terrain::structure::{PlacementScope, StructurePlacement, StructurePlacementEvents};
use std::collections::BTreeSet;

type Random = WorldgenRandom<XoroshiroRandomSource>;

pub(in crate::terrain) trait Level {
    fn read(&self, p: Pos) -> u32;
    fn write(&mut self, p: Pos, id: u32, post: bool);
    fn biome_id(&self, p: Pos) -> u32;
    fn ocean_floor_y(&mut self, x: i32, z: i32) -> i32;
}

pub(super) struct Palette {
    planks: u32,
    log: u32,
    fence: u32,
    attached: [u32; 4],
    torch: [u32; 4],
    rail: [u32; 2],
    chain: u32,
    cave_air: u32,
    web: u32,
    spawner: u32,
    protected: [&'static str; 4],
}

impl Palette {
    pub(super) fn load(registry: &RegistrySnapshot, mesa: bool) -> io::Result<Self> {
        let id = |name: &str| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid(format!("missing mineshaft material {name}")))
        };
        let variant = |name: &str, key: &str, value: &str| -> io::Result<u32> {
            let state = &registry.block_states()[id(name)? as usize];
            let props: Vec<_> = state
                .pairs()
                .map(|(k, v)| (k, if key == k { value } else { v }))
                .collect();
            registry
                .block_state_id(name, &props)
                .ok_or_else(|| invalid("invalid mineshaft material state"))
        };
        let (plank, wood, fence) = if mesa {
            (
                "minecraft:dark_oak_planks",
                "minecraft:dark_oak_log",
                "minecraft:dark_oak_fence",
            )
        } else {
            (
                "minecraft:oak_planks",
                "minecraft:oak_log",
                "minecraft:oak_fence",
            )
        };
        let support = |dir| variant(fence, dir, "true");
        let torch = |dir| variant("minecraft:wall_torch", "facing", dir);
        Ok(Self {
            planks: id(plank)?,
            log: id(wood)?,
            fence: id(fence)?,
            attached: [
                support("north")?,
                support("south")?,
                support("west")?,
                support("east")?,
            ],
            torch: [
                torch("north")?,
                torch("south")?,
                torch("west")?,
                torch("east")?,
            ],
            rail: [
                variant("minecraft:rail", "shape", "north_south")?,
                variant("minecraft:rail", "shape", "east_west")?,
            ],
            chain: id("minecraft:iron_chain")?,
            cave_air: id("minecraft:cave_air")?,
            web: id("minecraft:cobweb")?,
            spawner: id("minecraft:spawner")?,
            protected: [plank, wood, fence, "minecraft:iron_chain"],
        })
    }
}

/// Only the mutable per-pass spider flags are local. The immutable geometry
/// cache is also used by /locate and never advances during decoration.
pub(in crate::terrain) struct Replay<'a> {
    catalog: &'a Catalog,
    starts: Vec<Arc<Start>>,
    placed: BTreeSet<(ChunkPos, usize)>,
    seed: i64,
    events: Option<&'a StructurePlacementEvents>,
}

impl<'a> StructurePlan<'a> {
    pub(in crate::terrain) fn mine_replay(
        &self,
        terrain: &TerrainSampler,
        target: ChunkPos,
    ) -> io::Result<Option<Replay<'a>>> {
        let Some(catalog) = self.mineshafts else {
            return Ok(None);
        };
        let starts = self.mineshafts_near(terrain, target)?;
        Ok((!starts.is_empty()).then_some(Replay {
            catalog,
            starts,
            placed: BTreeSet::new(),
            seed: self.seed,
            events: self.placement_events,
        }))
    }
}

impl Replay<'_> {
    pub(in crate::terrain) fn order(&self, mesa: bool) -> Option<(i32, i32)> {
        self.starts
            .iter()
            .find(|s| s.mesa == mesa)
            .map(|s| (s.step, s.index))
    }

    pub(in crate::terrain) fn place(
        &mut self,
        level: &mut impl Level,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        mesa: bool,
        out: Option<&mut Vec<TemplateSlice>>,
    ) {
        let mut starts: Vec<_> = self
            .starts
            .iter()
            .map(Arc::as_ref)
            .filter(|s| s.mesa == mesa && s.intersects(chunk, 0))
            .collect();
        if starts.is_empty() {
            return;
        }
        Start::order(&mut starts);
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, starts[0].index, starts[0].step);
        let mut out = out;
        for start in starts {
            let kind = TemplateKind::Mineshaft { mesa };
            let mut scope = PlacementScope::begin(
                self.events, StructurePlacement::natural(kind.name(), start.source, chunk, -64, 319),
            );
            let mut writes = Writes::default();
            for (i, &piece) in start.pieces.iter().enumerate() {
                let [x, _, z, x1, _, z1] = piece.bb;
                if chunk.x < x >> 4 || chunk.x > x1 >> 4 || chunk.z < z >> 4 || chunk.z > z1 >> 4 {
                    continue;
                }
                let mut b = Builder {
                    level,
                    registry,
                    chunk,
                    piece,
                    palette: &self.catalog.palette[usize::from(mesa)],
                    rng: &mut rng,
                    writes: &mut writes,
                    scope: scope.as_mut(),
                };
                if b.blocked(self.catalog) {
                    continue;
                }
                match piece.kind {
                    Kind::Room => b.room(&start.entrances),
                    Kind::Stairs => b.stairs(),
                    Kind::Crossing { upper } => b.crossing(upper),
                    Kind::Corridor {
                        rails,
                        sections,
                        spiders,
                    } => {
                        let key = (start.source, i);
                        if b.corridor(
                            self.catalog,
                            sections,
                            rails,
                            spiders,
                            !self.placed.contains(&key),
                        ) {
                            self.placed.insert(key);
                        }
                    }
                }
            }
            if let Some(mut scope) = scope {
                for edit in scope.replay_final_blocks() {
                    if registry.block_state(edit.state).is_none() {
                        continue;
                    }
                    level.write(edit.pos, edit.state, false);
                    let [x, _, z] = edit.pos;
                    if ChunkPos::new(x >> 4, z >> 4) == chunk {
                        writes.record(registry, edit.pos, edit.state, edit.data);
                    }
                }
            }
            if let Some(slices) = out.as_deref_mut() {
                slices.push(TemplateSlice {
                    source: start.source,
                    chunk,
                    kind,
                    start: start.nbt(|i| self.placed.contains(&(start.source, i))),
                    random_draws: rng.count(),
                    blocks: writes.blocks.into_iter().collect(),
                    block_entities: writes.entities.into_values().collect(),
                    pending_spawns: writes.carts,
                    block_ticks: vec![],
                    water_ticks: vec![],
                    fluid_ticks: vec![],
                });
            }
        }
    }
}

#[derive(Default)]
struct Writes {
    blocks: BTreeMap<Pos, u32>,
    entities: BTreeMap<Pos, TemplateBlockEntity>,
    carts: Vec<Compound>,
}

impl Writes {
    fn record(&mut self, registry: &RegistrySnapshot, pos: Pos, state: u32, data: Option<Compound>) {
        self.blocks.insert(pos, state);
        self.entities.remove(&pos);
        if let Some(data) = data
            && registry.block_metadata(state).is_some_and(|meta| meta.has_block_entity)
        {
            let block = registry.block_state(state).unwrap().name.clone();
            self.entities.insert(pos, TemplateBlockEntity { pos, block, data });
        }
    }
}

struct Builder<'a, L> {
    level: &'a mut L,
    registry: &'a RegistrySnapshot,
    chunk: ChunkPos,
    piece: Piece,
    palette: &'a Palette,
    rng: &'a mut Random,
    writes: &'a mut Writes,
    scope: Option<&'a mut PlacementScope>,
}

impl<L: Level> Builder<'_, L> {
    fn inside(&self, [x, y, z]: Pos) -> bool {
        self.chunk.x == x >> 4 && self.chunk.z == z >> 4 && (-63..320).contains(&y)
    }
    fn meta(&self, p: Pos) -> &BlockMetadata {
        self.registry
            .block_metadata(self.level.read(p))
            .expect("validated terrain metadata")
    }
    fn name(&self, p: Pos) -> &str {
        &self.registry.block_states()[self.level.read(p) as usize].name
    }
    fn liquid(&self, p: Pos) -> bool {
        matches!(self.name(p), "minecraft:water" | "minecraft:lava")
    }
    fn replaceable(&self, p: Pos) -> bool {
        self.meta(p).is_air
            || self.liquid(p)
            || matches!(
                self.name(p),
                "minecraft:glow_lichen" | "minecraft:seagrass" | "minecraft:tall_seagrass"
            )
    }
    fn air(&self, local: Pos) -> bool {
        let p = self.piece.world(local);
        !self.inside(p) || self.meta(p).is_air
    }
    fn interior(&mut self, local: Pos) -> bool {
        let [x, y, z] = self.piece.world(local);
        self.inside([x, y + 1, z]) && y + 1 < self.level.ocean_floor_y(x, z)
    }

    fn blocked(&self, catalog: &Catalog) -> bool {
        let [x, y, z, x1, y1, z1] = self.piece.bb;
        let (cx, cz) = (self.chunk.x << 4, self.chunk.z << 4);
        let (x, x1) = ((x - 1).max(cx), (x1 + 1).min(cx + 15));
        let (z, z1) = ((z - 1).max(cz), (z1 + 1).min(cz + 15));
        let (y, y1) = ((y - 1).max(-63), (y1 + 1).min(319));
        let center = [(x + x1) / 2, (y + y1) / 2, (z + z1) / 2];
        if catalog.blocking.contains(&self.level.biome_id(center)) {
            return true;
        }
        for i in x..=x1 {
            for k in z..=z1 {
                if self.liquid([i, y, k]) || self.liquid([i, y1, k]) {
                    return true;
                }
            }
            for j in y + 1..y1 {
                if self.liquid([i, j, z]) || self.liquid([i, j, z1]) {
                    return true;
                }
            }
        }
        for k in z + 1..z1 {
            for j in y + 1..y1 {
                if self.liquid([x, j, k]) || self.liquid([x1, j, k]) {
                    return true;
                }
            }
        }
        false
    }
    fn write(&mut self, p: Pos, id: u32, post: bool) -> u32 {
        self.write_with_data(p, id, post, None)
    }

    fn write_with_data(&mut self, p: Pos, id: u32, post: bool, mut data: Option<Compound>) -> u32 {
        let state = if let Some(mut scope) = self.scope.take() {
            let transformed = scope.block_with_data(|pos| self.level.read(pos), p, id, &mut data);
            for edit in scope.take_block_edits() {
                self.write_raw(edit.pos, edit.state, false, edit.data);
            }
            self.scope = Some(scope);
            self.registry.block_state(transformed).map_or(id, |_| transformed)
        } else {
            id
        };
        self.write_raw(p, state, post, data);
        state
    }

    fn write_raw(&mut self, p: Pos, state: u32, post: bool, data: Option<Compound>) {
        if self.registry.block_state(state).is_none() {
            return;
        }
        self.level.write(p, state, post);
        if self.inside(p) {
            self.writes.record(self.registry, p, state, data);
        }
    }

    fn spawn(&mut self, mut entity: Compound) {
        let allowed = if let Some(mut scope) = self.scope.take() {
            let allowed = scope.entity(|pos| self.level.read(pos), &mut entity);
            for edit in scope.take_block_edits() {
                self.write_raw(edit.pos, edit.state, false, edit.data);
            }
            self.scope = Some(scope);
            allowed
        } else {
            true
        };
        if allowed {
            self.writes.carts.push(entity);
        }
    }
    fn place(&mut self, local: Pos, id: u32) {
        let p = self.piece.world(local);
        if self.inside(p) && !self.palette.protected.contains(&self.name(p)) {
            let post = self.palette.attached.contains(&id) || self.palette.torch.contains(&id);
            self.write(p, id, post);
        }
    }
    fn carve(&mut self, [x, y, z, x1, y1, z1]: Bounds) {
        for j in y..=y1 {
            for i in x..=x1 {
                for k in z..=z1 {
                    self.place([i, j, k], self.palette.cave_air);
                }
            }
        }
    }
    fn floor(&mut self, local: Pos) {
        let p = self.piece.world(local);
        if self.interior(local) && self.inside(p) && self.meta(p).sturdy_faces & 2 == 0 {
            self.write(p, self.palette.planks, false);
        }
    }
    fn room(&mut self, entrances: &[Bounds]) {
        let [x, y, z, x1, y1, z1] = self.piece.bb;
        self.carve([x, y + 1, z, x1, y + 3, z1]);
        for &[i, _, k, i1, j1, k1] in entrances {
            self.carve([i, j1 - 2, k, i1, j1, k1]);
        }
        let rx = (x1 - x + 1) as f32 * 0.5;
        let rz = (z1 - z + 1) as f32 * 0.5;
        let y = y + 4;
        for j in y..=y1 {
            let dy = (j - y) as f32 / (y1 - y + 1) as f32;
            for i in x..=x1 {
                let dx = (i as f32 - (x as f32 + rx)) / rx;
                for k in z..=z1 {
                    let dz = (k as f32 - (z as f32 + rz)) / rz;
                    if dx * dx + dy * dy + dz * dz <= 1.05 {
                        self.place([i, j, k], self.palette.cave_air);
                    }
                }
            }
        }
    }
    fn stairs(&mut self) {
        self.carve([0, 5, 0, 2, 7, 1]);
        self.carve([0, 0, 7, 2, 2, 8]);
        for i in 0..5 {
            self.carve([0, 5 - i - i32::from(i < 4), 2 + i, 2, 7 - i, 2 + i]);
        }
    }
    fn crossing(&mut self, upper: bool) {
        let [x, y, z, x1, y1, z1] = self.piece.bb;
        for base in [y, y + 4].into_iter().take(if upper { 2 } else { 1 }) {
            self.carve([x + 1, base, z, x1 - 1, base + 2, z1]);
            self.carve([x, base, z + 1, x1, base + 2, z1 - 1]);
        }
        if upper {
            self.carve([x + 1, y + 3, z + 1, x1 - 1, y + 3, z1 - 1]);
        }
        for i in [x + 1, x1 - 1] {
            for k in [z + 1, z1 - 1] {
                if !self.air([i, y1 + 1, k]) {
                    for j in y..=y1 {
                        self.place([i, j, k], self.palette.planks);
                    }
                }
            }
        }
        for i in x..=x1 {
            for k in z..=z1 {
                self.floor([i, y - 1, k]);
            }
        }
    }
}
mod corridor;

#[cfg(test)]
#[test]
fn mineshaft_transformers_see_prior_writes_and_filter_spawns_in_scope() -> io::Result<()> {
    use crate::terrain::structure::{StructureRegion, StructureTransformer};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct TestLevel(BTreeMap<Pos, u32>);

    impl Level for TestLevel {
        fn read(&self, pos: Pos) -> u32 { self.0.get(&pos).copied().unwrap_or(0) }
        fn write(&mut self, pos: Pos, state: u32, _: bool) { self.0.insert(pos, state); }
        fn biome_id(&self, _: Pos) -> u32 { 0 }
        fn ocean_floor_y(&mut self, _: i32, _: i32) -> i32 { 63 }
    }

    struct Transformer {
        pos: Pos,
        stone: u32,
        gold: u32,
        done: Arc<AtomicBool>,
    }

    impl StructureTransformer for Transformer {
        fn block(&mut self, region: &StructureRegion<'_>, pos: Pos, state: u32) -> u32 {
            assert_eq!(pos, self.pos);
            assert_eq!(region.block([32, 50, 0]), None);
            if state == self.stone {
                assert_eq!(region.block(pos), Some(0));
                self.gold
            } else {
                assert_eq!(region.block(pos), Some(self.gold));
                state
            }
        }

        fn entity(&mut self, region: &StructureRegion<'_>, entity: &mut Compound) -> bool {
            assert_eq!(entity.get("id"), Some(&Tag::String("minecraft:chest_minecart".into())));
            assert_eq!(region.block(self.pos), Some(0));
            false
        }
    }

    impl Drop for Transformer {
        fn drop(&mut self) {
            self.done.store(true, Ordering::Relaxed);
        }
    }

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let palette = Palette::load(&registry, false)?;
    let chunk = ChunkPos::new(0, 0);
    let piece = Graph::build(0, chunk).pieces[0];
    let pos = [piece.bb[0], piece.bb[1] + 1, piece.bb[2]];
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let gold = registry.default_block_state("minecraft:gold_block").unwrap();
    let placement = StructurePlacement::natural(NORMAL, chunk, chunk, -64, 319);
    let done = Arc::new(AtomicBool::new(false));
    let events: StructurePlacementEvents = Arc::new({
        let done = done.clone();
        move |event| {
            assert_eq!(event.structure, "minecraft:mineshaft");
            assert_eq!(event.bounds, [0, -63, 0, 15, 319, 15]);
            Some(Box::new(Transformer { pos, stone, gold, done: done.clone() }))
        }
    });
    let mut level = TestLevel::default();
    let mut writes = Writes::default();
    {
        let mut scope = PlacementScope::begin(Some(&events), placement);
        let mut rng = Random::new(XoroshiroRandomSource::new(0));
        let mut builder = Builder {
            level: &mut level, registry: &registry, chunk, piece, palette: &palette,
            rng: &mut rng, writes: &mut writes, scope: scope.as_mut(),
        };
        assert_eq!(builder.write(pos, stone, false), gold);
        assert_eq!(builder.level.read(pos), gold);
        assert_eq!(builder.write(pos, 0, false), 0);
        let mut cart = Compound::new();
        cart.insert("id", Tag::String("minecraft:chest_minecart".into()));
        builder.spawn(cart);
        assert!(builder.writes.carts.is_empty());
        assert!(!done.load(Ordering::Relaxed));
    }
    assert!(done.load(Ordering::Relaxed));
    assert_eq!(level.read(pos), 0);
    Ok(())
}
