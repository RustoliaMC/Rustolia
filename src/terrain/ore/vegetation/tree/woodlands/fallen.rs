use super::*;

impl Fallen {
    pub(super) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
        logs: [u32; 3],
    ) {
        place_log(grid, [x, y, z], logs[1]);
        if self.vines {
            for (i, [dx, dz]) in [[-1, 0], [1, 0], [0, -1], [0, 1]].into_iter().enumerate() {
                let p = [x + dx, y, z + dz];
                if random.next_bounded(3) > 0 && grid.air(p) {
                    grid.set(p, tree.vines[i]);
                }
            }
        }
        let [dx, dz] = [[0, -1], [1, 0], [0, 1], [-1, 0]][random.next_bounded(4) as usize];
        let length = random.next_int_inclusive(self.length[0], self.length[1]) - 2;
        let offset = 2 + random.next_bounded(2);
        let mut start = y + 1;
        for _ in 0..6 {
            let [xx, zz] = [x + offset * dx, z + offset * dz];
            if tree.info(grid, [xx, start, zz]).replaceable
                && grid.state([xx, start - 1, zz]).plant.sturdy
            {
                break;
            }
            start -= 1;
        }
        // The stump survives even when an obstacle or a third unsupported
        // block prevents the fallen portion from being placed.
        let mut positions = Vec::with_capacity(length as usize);
        let mut gap = 0;
        for i in offset..offset + length {
            let pos = [x + i * dx, start, z + i * dz];
            if !tree.info(grid, pos).replaceable {
                return;
            }
            gap = if grid.state([pos[0], start - 1, pos[2]]).plant.sturdy {
                0
            } else {
                gap + 1
            };
            if gap > 2 {
                return;
            }
            positions.push(pos);
        }
        for &pos in &positions {
            place_log(grid, pos, logs[if dx == 0 { 2 } else { 0 }]);
        }
        decorator_order(&mut positions);
        // AttachedToLogsDecorator shuffles a copy. ShelfMushroomDecorator
        // must still see the ordered endpoints to recover the log axis.
        let ordered = self.shelf.as_ref().map(|_| positions.clone());
        shuffle(&mut positions, random);
        for [xx, yy, zz] in positions {
            random.next_bounded(1); // the singleton direction list [UP]
            let pos = [xx, yy + 1, zz];
            if random.next_float() <= self.probability && grid.air(pos) {
                grid.set(pos, self.mushrooms.sample(pos, random).state);
            }
        }
        if let (Some(shelf), Some(logs)) = (&self.shelf, ordered) {
            shelf.place(grid, random, &logs, |_| {});
        }
    }
}

fn place_log(grid: &mut Grid, [x, y, z]: Pos, id: u32) {
    grid.set([x, y, z], id);
    for dy in 1..=2 {
        let above = [x, y + dy, z];
        if grid.air(above) {
            break;
        }
        grid.post_processing.push(above);
    }
}
