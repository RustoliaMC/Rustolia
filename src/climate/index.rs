//! Climate.RTree's stable bucket order and Moonrise nearest-leaf pruning.

use super::{Parameter, ParameterPoint, TargetPoint};
use std::cmp::Ordering;

const FANOUT: usize = 19;
const DIMENSIONS: usize = 7;

#[derive(Clone, Copy)]
struct Space([Parameter; DIMENSIONS]);

impl Space {
    fn point(p: &ParameterPoint) -> Self {
        let [a, b, c, d, e, f] = p.axes;
        Self([
            a,
            b,
            c,
            d,
            e,
            f,
            Parameter {
                min: p.offset,
                max: p.offset,
            },
        ])
    }

    fn bounds(order: &[usize], boxes: &[Self]) -> Self {
        let mut bounds = boxes[order[0]];
        for &i in &order[1..] {
            for (to, from) in bounds.0.iter_mut().zip(boxes[i].0) {
                to.min = to.min.min(from.min);
                to.max = to.max.max(from.max);
            }
        }
        bounds
    }

    fn cost(&self) -> i64 {
        self.0.iter().map(|p| p.max - p.min).sum()
    }

    fn magnitude(&self) -> i64 {
        self.0.iter().map(|p| ((p.min + p.max) / 2).abs()).sum()
    }

    fn compare(&self, other: &Self, start: usize, absolute: bool) -> Ordering {
        for d in 0..DIMENSIONS {
            let axis = (start + d) % DIMENSIONS;
            let center = |space: &Self| {
                let p = space.0[axis];
                let c = (p.min + p.max) / 2;
                if absolute { c.abs() } else { c }
            };
            let order = center(self).cmp(&center(other));
            if !order.is_eq() {
                return order;
            }
        }
        Ordering::Equal
    }

    fn distance(&self, target: &[i64; DIMENSIONS]) -> i64 {
        let mut total = 0i64;
        for (axis, &value) in self.0.iter().zip(target) {
            let d = axis.distance(value);
            total = total.wrapping_add(d.wrapping_mul(d));
        }
        total
    }
}

pub(super) struct Node {
    space: Space,
    kind: Kind,
}

enum Kind {
    Leaf(usize),
    Branch(Box<[Node]>),
}

impl Node {
    pub(super) fn build(points: &[ParameterPoint]) -> Self {
        let boxes = points.iter().map(Space::point).collect::<Vec<_>>();
        let mut order = (0..points.len()).collect::<Vec<_>>();
        Self::partition(&mut order, &boxes)
    }

    fn partition(order: &mut [usize], boxes: &[Space]) -> Self {
        let leaf = |i| Self {
            space: boxes[i],
            kind: Kind::Leaf(i),
        };
        if order.len() == 1 {
            return leaf(order[0]);
        }
        let space = Space::bounds(order, boxes);
        if order.len() <= FANOUT {
            order.sort_by_key(|&i| boxes[i].magnitude());
            let children = order.iter().copied().map(leaf).collect();
            return Self {
                space,
                kind: Kind::Branch(children),
            };
        }
        // Largest power of 19 strictly below this node's item count.
        let mut size = FANOUT;
        while size * FANOUT < order.len() {
            size *= FANOUT;
        }
        let mut best_cost = i64::MAX;
        let mut best_axis = 0;
        let mut buckets = Vec::new();
        for axis in 0..DIMENSIONS {
            // Sort the previous order, not the original indices. Equal center
            // coordinates retain the previous dimension's ordering.
            order.sort_by(|&a, &b| boxes[a].compare(&boxes[b], axis, false));
            let bounds = order
                .chunks(size)
                .map(|chunk| Space::bounds(chunk, boxes))
                .collect::<Vec<_>>();
            let cost = bounds.iter().map(Space::cost).sum();
            if cost < best_cost {
                best_cost = cost;
                best_axis = axis;
                buckets = bounds
                    .into_iter()
                    .zip(order.chunks(size).map(<[_]>::to_vec))
                    .collect();
            }
        }
        buckets.sort_by(|(a, _), (b, _)| a.compare(b, best_axis, true));
        let children = buckets
            .into_iter()
            .map(|(_, mut indices)| Self::partition(&mut indices, boxes))
            .collect();
        Self {
            space,
            kind: Kind::Branch(children),
        }
    }

    pub(super) fn nearest(&self, target: TargetPoint, mut best: Option<(usize, i64)>) -> usize {
        let [a, b, c, d, e, f] = target.0;
        self.visit(&[a, b, c, d, e, f, 0], &mut best);
        best.unwrap().0
    }

    fn visit(&self, target: &[i64; DIMENSIONS], best: &mut Option<(usize, i64)>) {
        match &self.kind {
            Kind::Leaf(i) => *best = Some((*i, self.space.distance(target))),
            Kind::Branch(children) => {
                for child in children {
                    let distance = child.space.distance(target);
                    if best.is_some_and(|(_, d)| distance >= d) {
                        continue;
                    }
                    match child.kind {
                        Kind::Leaf(i) => *best = Some((i, distance)),
                        Kind::Branch(_) => child.visit(target, best),
                    }
                }
            }
        }
    }
}
