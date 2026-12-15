//! BlockUtil.getLargestRectangleAround for an existing portal cell.
use super::*;

impl<F: FnMut(Pos) -> Option<BlockState>> Scan<F> {
    fn limit(
        &mut self,
        origin: Pos,
        axis: Axis,
        step: [i32; 2],
        limit: i32,
    ) -> Result<i32, Unavailable> {
        for n in 1..=limit {
            let p = axis.offset(origin, step[0] * n, step[1] * n);
            if self.cell(p)? != Cell::Portal(axis) {
                return Ok(n - 1);
            }
        }
        Ok(limit)
    }

    fn vertical(
        &mut self,
        base: Pos,
        axis: Axis,
        [down, up]: [i32; 2],
    ) -> Result<[i32; 2], Unavailable> {
        Ok([
            self.limit(base, axis, [0, -1], down)?,
            self.limit(base, axis, [0, 1], up)?,
        ])
    }
}

/// Find the portal rectangle used for entity entry/exit. Unlike the frame
/// check this is based on exact state identity, without checking for obsidian.
pub fn rectangle(
    origin: Pos,
    bounds: Range<i32>,
    read: impl FnMut(Pos) -> Option<BlockState>,
) -> Result<Option<Frame>, Unavailable> {
    let mut scan = Scan { bounds, read };
    let Cell::Portal(axis) = scan.cell(origin)? else {
        return Ok(None);
    };
    let left = scan.limit(origin, axis, [-1, 0], LIMIT)?;
    let right = scan.limit(origin, axis, [1, 0], LIMIT)?;
    let mut columns = vec![[0; 2]; (left + right + 1) as usize];
    let center = scan.vertical(origin, axis, [LIMIT; 2])?;
    columns[left as usize] = center;
    for (step, count) in [(-1, left), (1, right)] {
        let mut bounds = center;
        for n in 1..=count {
            let offset = n * step;
            bounds = scan.vertical(axis.offset(origin, offset, 0), axis, bounds)?;
            columns[(left + offset) as usize] = bounds;
        }
    }
    // Sweep candidate floors downwards from the origin. The monotone
    // stack and strict area comparison preserve Java's tie ordering.
    let mut best = Frame {
        min: origin,
        axis,
        width: 0,
        height: 0,
    };
    let mut stack = Vec::<usize>::with_capacity(columns.len());
    for floor in 0..=center[0] {
        let height = |i: usize| match columns.get(i) {
            Some(&[down, up]) if down >= floor => up + floor + 1,
            _ => 0,
        };
        stack.clear();
        for end in 0..=columns.len() {
            while let Some(&top) = stack.last()
                && height(top) > height(end)
            {
                stack.pop();
                let start = stack.last().map_or(0, |n| n + 1);
                let width = (end - start) as i32;
                if width * height(top) > best.width * best.height {
                    best = Frame {
                        min: axis.offset(origin, start as i32 - left, -floor),
                        axis,
                        width,
                        height: height(top),
                    };
                }
            }
            stack.push(end);
        }
    }
    Ok(Some(best))
}
