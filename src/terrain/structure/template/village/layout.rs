use super::jigsaw::{FreeSpace, Rng, add, neg, rotate, shuffle};
use super::*;
use crate::random::PositionalRandomFactory;

// PoolAliasLookup uses a separate positional stream. The two ranged
// spawners share one roll, independent of the ordinary jigsaw stream.
const SPAWNER: &str = "minecraft:trial_chambers/spawner/";
const CONTENTS: [&str; 4] = ["ranged", "slow_ranged", "melee", "small_melee"];

pub(super) fn is_alias(name: &str) -> bool {
    name.strip_prefix(SPAWNER)
        .and_then(|s| s.strip_prefix("contents/"))
        .is_some_and(|kind| CONTENTS.contains(&kind))
}

fn aliases(seed: i64, [x, y, z]: Pos) -> HashMap<String, String> {
    let mut rng = LegacyRandomSource::new(seed).fork_positional().at(x, y, z);
    let ranged = ["skeleton", "stray", "poison_skeleton"][rng.next_bounded(3) as usize];
    let melee = ["zombie", "husk", "spider"][rng.next_bounded(3) as usize];
    let small = ["slime", "cave_spider", "silverfish", "baby_zombie"][rng.next_bounded(4) as usize];
    CONTENTS
        .into_iter()
        .zip([ranged, ranged, melee, small])
        .map(|(kind, mob)| {
            (
                format!("{SPAWNER}contents/{kind}"),
                format!("{SPAWNER}{kind}/{mob}"),
            )
        })
        .collect()
}

pub(super) fn sockets<'a>(rng: &mut Rng, shape: &'a Shape) -> Vec<&'a Port> {
    let mut ports = shuffle(rng, shape.ports.iter().collect());
    // Java's stable sort keeps shuffled order among equal priorities.
    ports.sort_by_key(|p| std::cmp::Reverse(p.selection));
    ports
}

pub(super) struct Heights<'a> {
    terrain: &'a TerrainSampler,
    columns: HashMap<(i32, i32), i32>,
}

impl<'a> Heights<'a> {
    pub(super) fn new(terrain: &'a TerrainSampler) -> Self {
        Self {
            terrain,
            columns: HashMap::new(),
        }
    }
    pub(super) fn at(&mut self, x: i32, z: i32) -> i32 {
        *self.columns.entry((x, z)).or_insert_with(|| {
            self.terrain
                .base_height(x, z, |block| block != BaseBlock::Air)
        })
    }
}

struct Placer<'a, 'b, 'c> {
    catalog: &'a VillageCatalog,
    heights: &'b mut Heights<'c>,
    rng: Rng,
    aliases: HashMap<String, String>,
    max_depth: u8,
    expansion: bool,
}

impl Placer<'_, '_, '_> {
    fn attach(
        &mut self,
        piece: &mut Piece,
        port: &Port,
        anchor: Pos,
        target: Pos,
        space: &mut FreeSpace,
        depth: u8,
    ) -> Option<Piece> {
        let key = self.aliases.get(&port.pool).unwrap_or(&port.pool);
        let pool = self.catalog.pools.get(key)?;
        let fallback = &self.catalog.pools[&pool.fallback];
        let mut choices = if depth == self.max_depth {
            vec![]
        } else {
            shuffle(&mut self.rng, pool.ids.clone())
        };
        // Both weighted shuffles happen before the first placement attempt.
        choices.extend(shuffle(&mut self.rng, fallback.ids.clone()));
        let facing = neg(rotate(port.front, piece.turn));
        let top = rotate(port.top, piece.turn);
        let source_rigid = self.catalog.elements[piece.element].rigid;
        for choice in choices {
            let index = choice?;
            let element = &self.catalog.elements[index];
            let shape = &self.catalog.shapes[&element.name];
            for turn in shuffle(&mut self.rng, vec![0, 1, 2, 3]) {
                for socket in sockets(&mut self.rng, shape) {
                    if rotate(socket.front, turn) != facing
                        || (!port.rollable && top != rotate(socket.top, turn))
                        || (!socket.name.is_empty() && socket.name != port.target)
                    {
                        continue;
                    }
                    let delta = port.local[1] - socket.local[1] + port.front[1];
                    let mut origin = add(target, neg(rotate(socket.local, turn)));
                    if !source_rigid || !element.rigid {
                        origin[1] = self.heights.at(anchor[0], anchor[2]) - socket.local[1];
                    }
                    let mut child = Piece::at(shape.size, index, turn, origin);
                    if self.expansion && shape.expand > 0 {
                        child.bb[4] = child.bb[4].max(origin[1] + shape.expand + 1);
                    }
                    if !space.reserve(child.bb) {
                        continue;
                    }
                    if element.rigid {
                        child.ground = piece.ground - delta;
                    }
                    let join = if source_rigid {
                        anchor[1]
                    } else if element.rigid {
                        origin[1] + socket.local[1]
                    } else {
                        self.heights.at(anchor[0], anchor[2]) + delta / 2
                    };
                    piece.junction(
                        [target[0], join - port.local[1] + piece.ground, target[2]],
                        delta,
                        element.rigid,
                    );
                    child.junction(
                        [anchor[0], join - socket.local[1] + child.ground, anchor[2]],
                        -delta,
                        source_rigid,
                    );
                    return Some(child);
                }
            }
        }
        None
    }
}

pub(super) fn grow(
    catalog: &VillageCatalog,
    root: Piece,
    [x, y, z]: Pos,
    rng: Rng,
    heights: &mut Heights<'_>,
    seed: i64,
    command_depth: Option<u8>,
) -> io::Result<Vec<Piece>> {
    let aliases = if command_depth.is_none() && catalog.family == Family::Trial {
        aliases(seed, [root.origin[0], y, root.origin[2]])
    } else {
        HashMap::new()
    };
    if aliases.values().any(|key| !catalog.pools.contains_key(key)) {
        return Err(invalid("missing trial spawner pool"));
    }
    let (distance, pad) = if command_depth.is_some() {
        (128, 0)
    } else {
        match catalog.family {
            Family::Trial => (116, 10),
            Family::AncientCity => (116, 0),
            _ => (80, 0),
        }
    };
    let mut placer = Placer {
        catalog,
        heights,
        rng,
        aliases,
        expansion: command_depth.is_none(),
        max_depth: command_depth.unwrap_or(match catalog.family {
            Family::Trial => 20,
            Family::Outpost | Family::AncientCity | Family::Trail => 7,
            Family::Village => 6,
            Family::Camp => 2,
        }),
    };
    let mut spaces = vec![FreeSpace {
        outer: [
            x - distance,
            (-64 + pad).max(y - distance),
            z - distance,
            x + distance,
            (319 - pad).min(y + distance),
            z + distance,
        ],
        occupied: vec![root.bb],
    }];
    let mut pieces = vec![root];
    // SequencedPriorityIterator takes the highest pending priority first,
    // preserving insertion order within each level.
    let mut queues = [const { VecDeque::new() }; 4];
    queues[0].push_back((0usize, 0usize, 0u8));
    while let Some((index, outside, depth)) = queues.iter_mut().rev().find_map(VecDeque::pop_front)
    {
        let shape = &catalog.shapes[&catalog.elements[pieces[index].element].name];
        let mut inside = None;
        for port in sockets(&mut placer.rng, shape) {
            let piece = &mut pieces[index];
            let anchor = piece.transform(port.local);
            let target = add(anchor, rotate(port.front, piece.turn));
            let area = if (0..3).all(|i| (piece.bb[i]..=piece.bb[i + 3]).contains(&target[i])) {
                *inside.get_or_insert_with(|| {
                    spaces.push(FreeSpace {
                        outer: piece.bb,
                        occupied: vec![],
                    });
                    spaces.len() - 1
                })
            } else {
                outside
            };
            if let Some(child) =
                placer.attach(piece, port, anchor, target, &mut spaces[area], depth)
            {
                if pieces.len() >= 2048 {
                    return Err(invalid("jigsaw structure exceeded piece budget"));
                }
                if depth < placer.max_depth {
                    queues[usize::from(port.placement)].push_back((pieces.len(), area, depth + 1));
                }
                pieces.push(child);
            }
        }
    }
    Ok(pieces)
}
