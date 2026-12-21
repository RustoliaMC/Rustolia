use super::*;
use crate::blocks_extra::{Axis, Direction};
use crate::datapack::DataPackOverlay;
use crate::worldgen_templates::{
    TemplateCodec,
    pools::{StructurePoolElement, StructureTemplatePool, TemplatePoolHolder},
    processors::{
        ProcessorListHolder, ProcessorPlacement, StructureBlockInfo, StructureProcessor,
        StructureProcessorList,
    },
};
#[path = "processors.rs"]
mod processors;
use crate::protocol_game::ServerboundJigsawGeneratePacket;
use std::collections::{HashMap, VecDeque};

const JIGSAW: &str = "minecraft:jigsaw";
const EMPTY: &str = "minecraft:empty";
const MAX_DEPTH: i32 = 20;
const MAX_DISTANCE: i32 = 128;

#[derive(Clone)]
struct Socket {
    pos: Pos,
    front: Direction,
    top: Direction,
    rollable: bool,
    name: Identifier,
    target: Identifier,
    pool: Identifier,
    selection: i32,
    placement: i32,
}

fn string(fields: &Compound, key: &str) -> Option<String> {
    match fields.get(key)? {
        Tag::String(value) => Some(value.to_string_lossy()),
        _ => None,
    }
}

fn direction(name: &str) -> Option<Direction> {
    Some(match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => return None,
    })
}

impl Socket {
    fn read(pos: Pos, state: &BlockState, fields: &Compound) -> Option<Self> {
        if *state.name() != JIGSAW || string(fields, "id")?.as_str() != JIGSAW {
            return None;
        }
        let orientation = state.property("orientation")?.to_string_lossy();
        let (front, top) = orientation.split_once('_')?;
        let (front, top) = (direction(front)?, direction(top)?);
        if (front.axis() == Axis::Y && top.axis() == Axis::Y)
            || (front.axis() != Axis::Y && top != Direction::Up)
        {
            return None;
        }
        let identifier = |key| {
            string(fields, key)
                .unwrap_or_else(|| EMPTY.into())
                .parse()
                .ok()
        };
        let priority = |key| match fields.get(key) {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        Some(Self {
            pos,
            front,
            top,
            rollable: match string(fields, "joint").as_deref() {
                Some("rollable") => true,
                Some("aligned") => false,
                _ => front.axis() == Axis::Y,
            },
            name: identifier("name")?,
            target: identifier("target")?,
            pool: identifier("pool")?,
            selection: priority("selection_priority"),
            placement: priority("placement_priority"),
        })
    }

    fn accepts(&self, child: &Self, rotation: Rotation) -> bool {
        self.target == child.name
            && self.front == rotation.rotate(child.front).opposite()
            && (self.rollable || self.top == rotation.rotate(child.top))
    }

    fn at(&self, origin: Pos, rotation: Rotation) -> Self {
        Self {
            pos: add(origin, rotation.rotation().rotate_vector(self.pos)),
            front: rotation.rotate(self.front),
            top: rotation.rotate(self.top),
            ..self.clone()
        }
    }
}

fn add(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] + b[i])
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Pos,
    max: Pos,
}

impl Bounds {
    fn new(a: Pos, b: Pos) -> Self {
        Self {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        }
    }

    fn intersects(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    fn within(self, outer: Self) -> bool {
        (0..3).all(|i| self.min[i] >= outer.min[i] && self.max[i] <= outer.max[i])
    }

    fn require_editable(self, area: &EditableArea<'_>) -> io::Result<()> {
        let min = chunk_at(self.min, area.range)?;
        let max = chunk_at(self.max, area.range)?;
        for x in min.x..=max.x {
            for z in min.z..=max.z {
                editable(area.chunks, area.live, ChunkPos::new(x, z)).ok_or_else(unavailable)?;
            }
        }
        Ok(())
    }
}

struct PoolTemplate {
    template: Template,
    sockets: Vec<Socket>,
}

impl PoolTemplate {
    fn read(file: &TemplateFile) -> io::Result<Self> {
        let template = file.read()?;
        let mut sockets = Vec::new();
        for block in &template.blocks {
            let state = &template.palettes[0][block.state];
            if *state.name() != JIGSAW {
                continue;
            }
            if let Some(fields) = &block.entity {
                if let Some(pool) = string(fields, "pool") {
                    TemplateFile::resource(&pool.parse()?)?;
                }
                sockets.extend(Socket::read(block.pos, state, fields));
            }
        }
        sockets.sort_by_key(|socket| std::cmp::Reverse(socket.selection));
        Ok(Self { template, sockets })
    }
}

struct Piece {
    resource: Arc<PoolTemplate>,
    origin: Pos,
    rotation: Rotation,
    bounds: Bounds,
    processors: StructureProcessorList,
}

impl Piece {
    fn stage(
        &self,
        area: &EditableArea<'_>,
        batch: &mut BlockBatch,
        keep: bool,
        seed: i64,
    ) -> io::Result<()> {
        self.bounds.require_editable(area)?;
        let template = &self.resource.template;
        let transform = self.rotation.rotation();
        let key = area.key(self.origin)?;
        let registry = area.chunks[&key]
            .registry
            .as_deref()
            .ok_or_else(|| invalid("missing structure registry"))?;
        let placement = ProcessorPlacement {
            target_pos: self.origin,
            reference_pos: self.origin,
            debug_keep_jigsaws: keep,
        };
        let mut terrain = processors::Terrain {
            area,
            registry,
            staged: batch,
            seed,
        };
        let mut blocks = Vec::new();
        for block in &template.blocks {
            let state = transform_state(
                &template.palettes[0][block.state],
                Mirror::None,
                self.rotation,
            );
            let pos = add(self.origin, transform.rotate_vector(block.pos));
            let id = registry
                .block_id(&state)
                .ok_or_else(|| invalid("unknown structure palette state"))?;
            blocks.push((
                block.pos,
                StructureBlockInfo {
                    pos,
                    state: id,
                    nbt: block.entity.clone(),
                },
            ));
        }
        for block in processors::process(&mut terrain, &self.processors, placement, blocks)? {
            let state = registry
                .block_state(block.state)
                .ok_or_else(|| invalid("unknown processed state"))?;
            let state = state.pairs().fold(
                BlockState::new(state.name.as_str()),
                |state, (key, value)| state.with_property(key, value),
            );
            let nbt = block.nbt.filter(|_| {
                registry
                    .block_metadata(block.state)
                    .is_some_and(|meta| meta.has_block_entity)
            });
            batch.stage(area, block.pos, &state, nbt)?;
        }
        Ok(())
    }
}

fn placement_processors(
    legacy: bool,
    extra: Option<StructureProcessorList>,
) -> StructureProcessorList {
    let mut blocks = vec![
        VOID.parse().unwrap(),
        "minecraft:structure_block".parse().unwrap(),
    ];
    if legacy {
        blocks.push("minecraft:air".parse().unwrap());
    }
    let mut pipeline = vec![
        StructureProcessor::BlockIgnore { blocks },
        StructureProcessor::JigsawReplacement,
    ];
    if let Some(extra) = extra {
        pipeline.extend(extra.0);
    }
    StructureProcessorList(pipeline)
}

fn resolve_processors(
    packs: &DataPackOverlay,
    holder: &ProcessorListHolder,
) -> io::Result<StructureProcessorList> {
    match holder {
        ProcessorListHolder::Direct(processors) => Ok(processors.clone()),
        ProcessorListHolder::Reference(id) => {
            let key = id.to_string();
            if let Some(json) = packs.resource_json("minecraft:worldgen/processor_list", &key) {
                return StructureProcessorList::from_json(json);
            }
            use crate::data_worldgen_loot::{Pack, Registry, definitions};
            for definition in definitions(Pack::Vanilla, Registry::ProcessorList) {
                let definition = definition.map_err(io::Error::other)?;
                if definition.key.id.to_string() == key {
                    return StructureProcessorList::from_json(&definition.value);
                }
            }
            Err(invalid("unknown structure processor list"))
        }
    }
}

enum PoolResult {
    Attached((usize, usize)),
    Empty,
    NoMatch,
}

struct Layout<'a> {
    root: &'a Path,
    packs: &'a DataPackOverlay,
    files: HashMap<Identifier, Option<Arc<PoolTemplate>>>,
    pieces: Vec<Piece>,
    start: Pos,
    limits: Bounds,
    random: LegacyRandomSource,
}

impl Layout<'_> {
    fn attach(&mut self, source: &Socket) -> io::Result<Option<(usize, usize)>> {
        if source.pool.as_str() == EMPTY {
            return Ok(None);
        }
        let Some(pool) = self.pool(source.pool.as_str())? else {
            return self.attach_template(
                source,
                source.pool.clone(),
                placement_processors(false, None),
            );
        };
        match self.attach_pool(source, &pool)? {
            PoolResult::Attached(piece) => Ok(Some(piece)),
            PoolResult::Empty => Ok(None),
            PoolResult::NoMatch => {
                let fallback = match pool.fallback {
                    TemplatePoolHolder::Reference(id) => self.pool(&id.to_string())?,
                    TemplatePoolHolder::Direct(pool) => Some(*pool),
                };
                if let Some(pool) = fallback
                    && let PoolResult::Attached(piece) = self.attach_pool(source, &pool)?
                {
                    return Ok(Some(piece));
                }
                Ok(None)
            }
        }
    }

    fn pool(&self, id: &str) -> io::Result<Option<StructureTemplatePool>> {
        self.packs
            .resource_json("minecraft:worldgen/template_pool", id)
            .map(StructureTemplatePool::from_json)
            .transpose()
    }

    fn attach_pool(
        &mut self,
        source: &Socket,
        pool: &StructureTemplatePool,
    ) -> io::Result<PoolResult> {
        let mut candidates: Vec<_> = pool.elements.iter().collect();
        while !candidates.is_empty() {
            let total = candidates
                .iter()
                .try_fold(0i32, |total, entry| total.checked_add(entry.weight()))
                .ok_or_else(|| invalid("oversized structure pool"))?;
            let mut draw = self.random.next_bounded(total);
            let index = candidates
                .iter()
                .position(|entry| {
                    draw -= entry.weight();
                    draw < 0
                })
                .unwrap();
            let (element, legacy) = match &candidates.swap_remove(index).element {
                StructurePoolElement::Empty(_) => return Ok(PoolResult::Empty),
                StructurePoolElement::Single(element) => (element, false),
                StructurePoolElement::LegacySingle(element) => (element, true),
                _ => continue,
            };
            let mut processors = placement_processors(
                legacy,
                Some(resolve_processors(self.packs, &element.processors)?),
            );
            processors.0.extend(element.projection.processors().0);
            if let Some(piece) =
                self.attach_template(source, element.location.to_string().parse()?, processors)?
            {
                return Ok(PoolResult::Attached(piece));
            }
        }
        Ok(PoolResult::NoMatch)
    }

    fn attach_template(
        &mut self,
        source: &Socket,
        location: Identifier,
        processors: StructureProcessorList,
    ) -> io::Result<Option<(usize, usize)>> {
        let resource = match self.files.entry(location.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let file = TemplateFile::new(self.root, location)?;
                entry.insert(match PoolTemplate::read(&file) {
                    Ok(template) => Some(Arc::new(template)),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error),
                })
            }
        };
        let Some(resource) = resource else {
            return Ok(None);
        };
        let destination = add(source.pos, source.front.step());
        let mut rotations = Rotation::ALL;
        for len in (2..=rotations.len()).rev() {
            rotations.swap(len - 1, self.random.next_bounded(len as i32) as usize);
        }
        for rotation in rotations {
            let transform = rotation.rotation();
            for (index, socket) in resource.sockets.iter().enumerate() {
                if !source.accepts(socket, rotation) {
                    continue;
                }
                let local = transform.rotate_vector(socket.pos);
                let origin = std::array::from_fn(|i| destination[i] - local[i]);
                let bounds = Bounds::new(
                    origin,
                    add(
                        origin,
                        transform.rotate_vector(resource.template.size.map(|n| n - 1)),
                    ),
                );
                if !bounds.within(self.limits)
                    || bounds.intersects(Bounds::new(self.start, self.start))
                    || self
                        .pieces
                        .iter()
                        .any(|piece| bounds.intersects(piece.bounds))
                {
                    continue;
                }
                let piece = Piece {
                    resource: resource.clone(),
                    origin,
                    rotation,
                    bounds,
                    processors,
                };
                let id = self.pieces.len();
                self.pieces.push(piece);
                return Ok(Some((id, index)));
            }
        }
        Ok(None)
    }

    fn grow(&mut self, source: Socket, depth: i32) -> io::Result<()> {
        let Some((root, anchor)) = self.attach(&source)? else {
            return Ok(());
        };
        let root_bounds = self.pieces[root].bounds;
        let mut center = std::array::from_fn(|i| (root_bounds.min[i] + root_bounds.max[i]) / 2);
        center[1] = add(source.pos, source.front.step())[1];
        self.limits = Bounds::new(
            add(center, [-MAX_DISTANCE; 3]),
            add(center, [MAX_DISTANCE; 3]),
        );
        let mut queue = BTreeMap::<std::cmp::Reverse<i32>, VecDeque<_>>::new();
        queue
            .entry(std::cmp::Reverse(0))
            .or_default()
            .push_back((root, anchor, 0));
        while let Some(mut entry) = queue.first_entry() {
            let (id, anchor, level) = entry.get_mut().pop_front().unwrap();
            if entry.get().is_empty() {
                entry.remove();
            }
            if level == depth {
                continue;
            }
            let Piece {
                resource,
                origin,
                rotation,
                ..
            } = &self.pieces[id];
            let (resource, origin, rotation) = (resource.clone(), *origin, *rotation);
            for (index, socket) in resource.sockets.iter().enumerate() {
                if index == anchor {
                    continue;
                }
                if let Some((child, anchor)) = self.attach(&socket.at(origin, rotation))? {
                    queue
                        .entry(std::cmp::Reverse(socket.placement))
                        .or_default()
                        .push_back((child, anchor, level + 1));
                }
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn generate_jigsaw(
        &self,
        view: &View,
        packet: ServerboundJigsawGeneratePacket,
    ) -> io::Result<()> {
        let depth = packet.levels.clamp(0, MAX_DEPTH);
        let range = self.dimension().build_range();
        let Ok(key) = chunk_at(packet.pos, &range) else {
            return Ok(());
        };
        if depth == 0 || self.staged_copy() || view.chunk(key).is_none() {
            return Ok(());
        }
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let mobs = self.mobs.clone();
        let root = self.save.root().to_owned();
        let world_seed = self.seed().unwrap_or_default();
        let seed = world_seed ^ crate::protocol::pack_position(packet.pos);
        let packs = self.current_datapacks().read().unwrap().overlay.clone();
        self.dispatch(view.center, RequestMode::Resident, move |chunks| {
            let area = EditableArea {
                chunks,
                live: &live,
                range: &range,
            };
            let Ok(key) = area.key(packet.pos) else {
                return;
            };
            let source = {
                let snapshot = chunks[&key].chunk.read().unwrap();
                let [x, y, z] = packet.pos;
                snapshot.block(x, y, z).and_then(|state| {
                    if *state.name() != JIGSAW {
                        return None;
                    }
                    let (_, entity) = snapshot.find_block_entity_id(packet.pos, JIGSAW).ok()??;
                    Socket::read(packet.pos, state, entity)
                })
            };
            let Some(source) = source else { return };
            let mut layout = Layout {
                root: &root,
                packs: &packs,
                files: HashMap::new(),
                pieces: Vec::new(),
                start: packet.pos,
                limits: Bounds::new(
                    add(packet.pos, [-MAX_DISTANCE; 3]),
                    add(packet.pos, [MAX_DISTANCE; 3]),
                ),
                random: LegacyRandomSource::new(seed),
            };
            if layout.grow(source, depth).is_err() {
                return;
            }
            let mut batch = BlockBatch::default();
            for piece in &layout.pieces {
                if piece
                    .stage(&area, &mut batch, packet.keep_jigsaws, world_seed)
                    .is_err()
                {
                    return;
                }
            }
            batch.commit(chunks, &dirty, false);
            if let Some(sim) = mobs.get() {
                let area = EditableArea {
                    chunks,
                    live: &live,
                    range: &range,
                };
                for piece in layout.pieces {
                    for entity in &piece.resource.template.entities {
                        entity.clone().place(
                            &area,
                            sim,
                            piece.origin,
                            Mirror::None,
                            piece.rotation,
                        );
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_jigsaw_respects_aligned_and_rollable_sockets() {
        let mut source = Socket {
            pos: [0; 3],
            front: Direction::Up,
            top: Direction::North,
            rollable: false,
            name: "fixture:start".parse().unwrap(),
            target: "fixture:socket".parse().unwrap(),
            pool: "fixture:piece".parse().unwrap(),
            selection: 0,
            placement: 0,
        };
        let child = Socket {
            front: Direction::Down,
            top: Direction::West,
            name: source.target.clone(),
            ..source.clone()
        };
        assert!(!source.accepts(&child, Rotation::None));
        assert!(source.accepts(&child, Rotation::Clockwise90));
        source.rollable = true;
        assert!(source.accepts(&child, Rotation::None));
        assert!(!source.accepts(&source, Rotation::Clockwise90));
    }

    #[test]
    fn operator_jigsaw_resolves_pool_processor_and_template_resources() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        crate::datapack::tests::write_pack(
            root.path(),
            "fixture",
            None,
            &[
                (
                    "fixture/worldgen/template_pool/entrance.json",
                    r#"{"fallback":"minecraft:empty","elements":[{"weight":1,"element":{
                        "element_type":"minecraft:single_pool_element","location":"fixture:piece",
                        "processors":"fixture:decay","projection":"terrain_matching"
                    }}]}"#,
                ),
                (
                    "fixture/worldgen/processor_list/decay.json",
                    r#"{"processors":[{"processor_type":"minecraft:block_rot","integrity":0.25}]}"#,
                ),
            ],
        )?;
        let packs = DataPackOverlay::discover(root.path(), &[], &[])?;
        assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
        let template = crate::nbt::snbt::compound(
            r#"{size:[1,1,1],palette:[{Name:"minecraft:jigsaw",Properties:{orientation:"north_up"}}],
                blocks:[{pos:[0,0,0],state:0,nbt:{id:"minecraft:jigsaw",name:"fixture:socket",
                    final_state:"minecraft:structure_void",pool:"minecraft:empty"}}],
                entities:[{pos:[0.5d,0.5d,0.5d],blockPos:[0,0,0],nbt:{id:"minecraft:pig",Tags:["fixture"]}}]}"#,
        ).unwrap();
        TemplateFile::new(root.path(), "fixture:piece".parse()?)?.write(&template)?;
        let start = [20, 65, 20];
        let mut layout = Layout {
            root: root.path(),
            packs: &packs.overlay,
            files: HashMap::new(),
            pieces: Vec::new(),
            start,
            limits: Bounds::new(add(start, [-8; 3]), add(start, [8; 3])),
            random: LegacyRandomSource::new(7),
        };
        let source = Socket {
            pos: start,
            front: Direction::South,
            top: Direction::Up,
            rollable: false,
            name: "fixture:start".parse()?,
            target: "fixture:socket".parse()?,
            pool: "fixture:entrance".parse()?,
            selection: 0,
            placement: 0,
        };
        let (index, _) = layout
            .attach(&source)?
            .expect("configured pool placed its piece");
        let piece = &layout.pieces[index];
        assert_eq!(piece.origin, [20, 65, 21]);
        assert!(matches!(
            &piece.processors.0[2..],
            [
                StructureProcessor::BlockRot {
                    integrity: 0.25,
                    ..
                },
                StructureProcessor::Gravity { offset: -1, .. },
            ]
        ));
        let Some(Tag::List(entries)) = template.get("entities") else {
            unreachable!()
        };
        assert_eq!(piece.resource.template.entities[0].to_tag(), entries[0]);
        Ok(())
    }
}
