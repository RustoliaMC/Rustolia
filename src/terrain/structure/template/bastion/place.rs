use super::*;
use crate::random::{XoroshiroRandomSource, position_seed};

type Draws = WorldgenRandom<XoroshiroRandomSource>;

fn process(rules: &[Rule], name: &str, [x, y, z]: Pos, reference_y: i32, original: u32) -> u32 {
    // RuleProcessor starts a fresh stream at every absolute position.
    // A nonmatching input block consumes no draw from that stream.
    let mut rng = LegacyRandomSource::new(position_seed(x, y, z));
    for rule in rules {
        let matched = match &rule.predicate {
            Predicate::Block {
                name: input,
                chance,
            } => input == name && rng.next_float() < *chance,
            Predicate::Height { distance, chance } => {
                let t = ((y - reference_y).abs() as f32 / *distance as f32).min(1.0);
                rng.next_float() <= t * chance
            }
        };
        if matched {
            return rule.output;
        }
    }
    original
}

impl Container {
    fn place(&self, pos: Pos, rng: &mut Draws) -> Compound {
        match self {
            Self::Chest(table) => GeneratedChest {
                pos,
                loot_table: table,
                loot_seed: rng.next_long(),
            }
            .to_nbt(),
            Self::Spawner(tag) => {
                let mut tag = tag.clone();
                for (k, n) in ["x", "y", "z"].into_iter().zip(pos) {
                    tag.insert(k, Tag::Int(n));
                }
                tag
            }
        }
    }
}

impl BastionStart<'_> {
    pub(in crate::terrain) fn random(&self, chunk: ChunkPos) -> Draws {
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, self.index, self.step);
        rng
    }
    /// All pinned processors accept any destination state. The jigsaws
    /// use known shapes and no water sources occur in these Nether chunks.
    pub fn place_chunk(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
    ) -> io::Result<TemplateSlice> {
        self.place_with(registry, chunk, &mut self.random(chunk))
    }
    pub(in crate::terrain) fn place_with(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        rng: &mut Draws,
    ) -> io::Result<TemplateSlice> {
        self.place_transformed(registry, chunk, rng, |_| 0, None)
    }

    pub(in crate::terrain) fn source(&self) -> ChunkPos {
        self.source
    }

    pub(in crate::terrain) fn place_transformed(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        rng: &mut Draws,
        read: impl Fn(Pos) -> u32,
        mut placement: Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<TemplateSlice> {
        if !self.intersects(chunk, 0) {
            return Err(invalid("outside bastion references"));
        }
        let mut blocks = BTreeMap::new();
        let mut containers = BTreeMap::new();
        let mut pending_spawns = vec![];
        let inside =
            |[x, y, z]: Pos| x >> 4 == chunk.x && z >> 4 == chunk.z && (1..256).contains(&y);
        let reference_y = self.pieces[0].bb[1];
        for piece in &self.pieces {
            let [x, _, z, u, _, v] = piece.bb;
            if !(x >> 4..=u >> 4).contains(&chunk.x) || !(z >> 4..=v >> 4).contains(&chunk.z) {
                continue;
            }
            let element = &self.catalog.elements[piece.element];
            let shape = &self.catalog.shapes[&element.name];
            let rules = &self.catalog.rules[&element.processors];
            for (i, b) in shape.cells.iter().enumerate() {
                let pos = piece.transform(b.local);
                if !inside(pos) {
                    continue;
                }
                let id = b.states[piece.turn];
                let state = registry
                    .block_state(id)
                    .ok_or_else(|| invalid("missing bastion state"))?;
                let output = process(rules, &state.name, pos, reference_y, id);
                let mut data = shape.containers.get(&i).filter(|_| output == id)
                    .map(|tag| tag.place(pos, rng));
                let output = placement.as_mut().map_or(output, |scope| {
                    let edit = scope.block_with_data(
                        |p| blocks.get(&p).copied().unwrap_or_else(|| read(p)),
                        pos,
                        output,
                        &mut data,
                    );
                    for edit in scope.take_block_edits().into_iter().filter(|edit| inside(edit.pos)) {
                        write(registry, &mut blocks, &mut containers, edit.pos, edit.state, edit.data);
                    }
                    registry.block_state(edit).map_or(output, |_| edit)
                });
                write(registry, &mut blocks, &mut containers, pos, output, data);
            }
            for entity in &shape.entities {
                let block = piece.transform(entity.block);
                if inside(block) {
                    let mut request = entity.spawn(block, piece.turn, [0; 3], piece.origin);
                    if placement.as_mut().is_none_or(|scope| {
                        let allowed = scope.entity(
                            |p| blocks.get(&p).copied().unwrap_or_else(|| read(p)),
                            &mut request,
                        );
                        for edit in scope.take_block_edits().into_iter().filter(|edit| inside(edit.pos)) {
                            write(registry, &mut blocks, &mut containers, edit.pos, edit.state, edit.data);
                        }
                        allowed
                    }) {
                        pending_spawns.push(request);
                    }
                }
            }
        }
        if let Some(mut scope) = placement {
            for edit in scope.replay_final_blocks().into_iter().filter(|edit| inside(edit.pos)) {
                write(registry, &mut blocks, &mut containers, edit.pos, edit.state, edit.data);
            }
        }
        let mut block_entities: Vec<_> = containers.into_values().collect();
        block_entities.sort_by_key(|e| {
            let [x, y, z] = e.pos;
            [y, z, x]
        });
        Ok(TemplateSlice {
            source: self.source,
            chunk,
            kind: TemplateKind::Bastion,
            start: if chunk == self.source {
                self.to_nbt()
            } else {
                Compound::new()
            },
            random_draws: rng.count(),
            blocks: blocks.into_iter().collect(),
            block_entities,
            pending_spawns,
            water_ticks: vec![],
            fluid_ticks: vec![],
            block_ticks: vec![],
        })
    }
}

fn write(
    registry: &RegistrySnapshot,
    blocks: &mut BTreeMap<Pos, u32>,
    containers: &mut BTreeMap<Pos, TemplateBlockEntity>,
    pos: Pos,
    state: u32,
    data: Option<Compound>,
) {
    let Some(block) = registry.block_state(state) else { return };
    blocks.insert(pos, state);
    containers.remove(&pos);
    if let Some(data) = data
        && registry.block_metadata(state).is_some_and(|meta| meta.has_block_entity)
    {
        containers.insert(pos, TemplateBlockEntity { pos, block: block.name.clone(), data });
    }
}
