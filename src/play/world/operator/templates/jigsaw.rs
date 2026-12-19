use super::*;
use crate::blocks_extra::{Axis, Direction};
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
}

impl Piece {
    fn stage(&self, area: &EditableArea<'_>, batch: &mut BlockBatch, keep: bool) -> io::Result<()> {
        self.bounds.require_editable(area)?;
        let template = &self.resource.template;
        let transform = self.rotation.rotation();
        for block in &template.blocks {
            let mut state = transform_state(
                &template.palettes[0][block.state],
                Mirror::None,
                self.rotation,
            );
            let mut entity = block.entity.clone();
            let pos = add(self.origin, transform.rotate_vector(block.pos));
            if !keep && *state.name() == JIGSAW {
                let final_state = entity.as_ref().and_then(|nbt| string(nbt, "final_state"));
                let registry = area.chunks[&chunk_at(pos, area.range)?].registry.as_deref();
                let Some(replacement) =
                    replacement(final_state.as_deref().unwrap_or("minecraft:air"), registry)
                else {
                    continue;
                };
                state = replacement;
                entity = None;
            }
            if *state.name() != VOID {
                batch.stage(area, pos, &state, entity)?;
            }
        }
        Ok(())
    }
}

fn replacement(raw: &str, registry: Option<&RegistrySnapshot>) -> Option<BlockState> {
    let (name, props) = match raw.split_once('[') {
        None => (raw, ""),
        Some((name, rest)) => (name, rest.strip_suffix(']')?),
    };
    let id: ResourceId = name.parse().ok()?;
    let name = id.to_string();
    let mut state = BlockState::new(name.as_str());
    if let Some(registry) = registry {
        let default = registry.block_state(registry.default_block_state(&name)?)?;
        for (key, value) in default.pairs() {
            state = state.with_property(key, value);
        }
    }
    let mut seen = HashSet::new();
    for property in props.split_terminator(',') {
        let (key, value) = property.split_once('=')?;
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty() || value.is_empty() || !seen.insert(key) {
            return None;
        }
        state = state.with_property(key, value);
    }
    if registry.is_some_and(|registry| registry.block_id(&state).is_none()) {
        return None;
    }
    Some(state)
}

struct Layout<'a> {
    root: &'a Path,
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
        // A saved template with the pool's resource ID acts as a single rigid
        // pool element. It has no configured fallback pool.
        let resource = match self.files.entry(source.pool.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let file = TemplateFile::new(self.root, source.pool.clone())?;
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
        let seed = self.seed().unwrap_or_default() ^ crate::protocol::pack_position(packet.pos);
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
                if piece.stage(&area, &mut batch, packet.keep_jigsaws).is_err() {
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
}
