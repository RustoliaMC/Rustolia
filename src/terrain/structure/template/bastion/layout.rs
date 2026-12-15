use super::*;

use super::jigsaw::{FreeSpace, Rng, add, neg, rotate, shuffle};

impl Piece {
    pub(super) fn new(catalog: &BastionCatalog, element: usize, turn: usize, origin: Pos) -> Self {
        let size = catalog.shapes[&catalog.elements[element].name].size;
        let mut piece = Self::at(size, element, turn, origin);
        piece.ground = 33 - origin[1];
        piece
    }
}
fn attach(
    catalog: &BastionCatalog,
    rng: &mut Rng,
    space: &mut FreeSpace,
    piece: &mut Piece,
    port: &Port,
    anchor: Pos,
    target: Pos,
) -> Option<Piece> {
    let opposite = neg(rotate(port.front, piece.turn));
    let up = rotate(port.top, piece.turn);
    for element in shuffle(rng, catalog.pools[&port.pool].clone()) {
        let shape = &catalog.shapes[&catalog.elements[element].name];
        for turn in shuffle(rng, vec![0, 1, 2, 3]) {
            for socket in shuffle(rng, shape.ports.iter().collect()) {
                if opposite != rotate(socket.front, turn)
                    || (!port.rollable && up != rotate(socket.top, turn))
                    || port.target != socket.name
                {
                    continue;
                }
                let origin = add(target, neg(rotate(socket.local, turn)));
                let mut child = Piece::new(catalog, element, turn, origin);
                if !space.reserve(child.bb) {
                    continue;
                }
                let delta = child.origin[1] - piece.origin[1];
                piece.junction(
                    [target[0], piece.origin[1] + piece.ground, target[2]],
                    delta,
                    true,
                );
                child.junction(
                    [
                        anchor[0],
                        anchor[1] - socket.local[1] + child.ground,
                        anchor[2],
                    ],
                    -delta,
                    true,
                );
                return Some(child);
            }
        }
    }
    None
}

pub(super) fn grow(
    catalog: &BastionCatalog,
    root: Piece,
    [x, y, z]: Pos,
    mut rng: Rng,
) -> io::Result<Vec<Piece>> {
    let mut spaces = vec![FreeSpace {
        outer: [x - 80, 0, z - 80, x + 80, y + 80, z + 80],
        occupied: vec![root.bb],
    }];
    let mut pieces = vec![root];
    // All bastion priorities are zero, so placement follows insertion
    // order. All fallback pools are empty at the depth limit of six.
    let mut queue = vec![(0, 0)];
    let mut next = 0;
    while next < queue.len() {
        let (outside, depth) = queue[next];
        let index = next;
        next += 1;
        if depth == 6 {
            continue;
        }
        let shape = &catalog.shapes[&catalog.elements[pieces[index].element].name];
        let mut inside = None;
        for port in shuffle(&mut rng, shape.ports.iter().collect()) {
            let piece = &mut pieces[index];
            let anchor = piece.transform(port.local);
            let target = add(anchor, rotate(port.front, piece.turn));
            // Interior connectors share a space exclusive to this parent.
            // Outer connectors use the same space that accepted the parent.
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
            if let Some(child) = attach(
                catalog,
                &mut rng,
                &mut spaces[area],
                piece,
                port,
                anchor,
                target,
            ) {
                if pieces.len() >= 2048 {
                    return Err(invalid("excessive bastion piece count"));
                }
                pieces.push(child);
                queue.push((area, depth + 1));
            }
        }
    }
    Ok(pieces)
}
