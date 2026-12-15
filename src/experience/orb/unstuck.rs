//! ExperienceOrb.unstuckIfPossible and Level.findFreePosition for a new
//! half-block orb. Existing and merged entities never use this placement pass.
use super::*;
use crate::physics::free;

const HALF: f64 = 0.25;
const MAX_BOXES: usize = 64;

impl Orb {
    // An absent cell, dynamic shape, or oversized query leaves the entity
    // at its original spawn point, just like a search with no free volume.
    pub(crate) fn unstuck_if_possible<'a>(
        &mut self,
        mut shapes: impl FnMut([i32; 3]) -> Option<&'a [CollisionBox]>,
    ) {
        let body = self.bounds();
        let search = inflate(body);
        let low = search.min.map(|n| n.floor() as i32 - 1);
        let high = search.max.map(|n| n.floor() as i32 + 1);
        let mut obstacles = Vec::new();
        let mut embedded = false;
        let mut remaining = 256;
        // At most 4 x 4 x 4 cells including overhanging neighbor shapes.
        for x in low[0]..=high[0] {
            for z in low[2]..=high[2] {
                for y in low[1]..=high[1] {
                    let Some(boxes) = shapes([x, y, z]) else {
                        return;
                    };
                    if boxes.len() > remaining {
                        return;
                    }
                    remaining -= boxes.len();
                    for shape in boxes {
                        let obstacle = shape.translated([x, y, z].map(f64::from));
                        if obstacle.intersects(&search) {
                            if obstacles.len() == MAX_BOXES {
                                return;
                            }
                            embedded |= obstacle.intersects(&body);
                            obstacles.push(inflate(obstacle));
                        }
                    }
                }
            }
        }
        if embedded {
            let [x, y, z] = self.pose.pos;
            let center = [x, y + HALF, z];
            let allowed = CollisionBox {
                min: center.map(|v| v - HALF),
                max: center.map(|v| v + HALF),
            };
            if let Ok(Some([x, y, z])) = free::closest(center, allowed, &obstacles) {
                self.pose.pos = [x, y - HALF, z];
            }
        }
    }
}

fn inflate(area: CollisionBox) -> CollisionBox {
    CollisionBox {
        min: area.min.map(|v| v - HALF),
        max: area.max.map(|v| v + HALF),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUBE: CollisionBox = CollisionBox {
        min: [0.; 3],
        max: [1.; 3],
    };

    #[test]
    fn unstuck_orb_matches_pinned_projection_gaps_and_tie_order() -> io::Result<()> {
        // ExperienceOrb.unstuckIfPossible with Level.findFreePosition,
        // substituting the loaded AABB list at the collision query.
        for (from, to) in [
            ([0.5, 0.94, 0.5], [0.5, 1., 0.5]),
            ([0.5, 0.75, 0.5], [0.5, 0.75, 0.5]),
            ([0.5, 0.751, 0.5], [0.5, 1., 0.5]),
            ([0.5, 0.750000001, 0.5], [0.5, 0.750000001, 0.5]),
            ([-0.125, 0.25, -0.125], [-0.25, 0.25, -0.125]),
            ([-0.125, 0.875, -0.125], [-0.25, 0.875, -0.125]),
            ([1.125, 0.25, 1.125], [1.125, 0.25, 1.25]),
            ([1.125, 0.875, 1.125], [1.125, 0.875, 1.25]),
            ([-0.125, -0.375, -0.125], [-0.125, -0.5, -0.125]),
            ([-16.1, 64., -32.2], [-16.1, 64., -32.25]),
        ] {
            let origin = if from[0] < -1. {
                [-16, 64, -32]
            } else {
                [0; 3]
            };
            let mut orb = Orb::new(1, [1; 16], 3, from, [0.; 3])?;
            orb.unstuck_if_possible(|at| Some(if at == origin { &[CUBE] } else { &[] }));
            assert_eq!(orb.pos(), to, "at {from:?}");
        }
        let walls = [
            CollisionBox {
                min: [0., 0., -1.],
                ..CUBE
            },
            CollisionBox {
                min: [-1., 0., 0.],
                ..CUBE
            },
        ];
        let mut orb = Orb::new(1, [1; 16], 3, [-0.125, 0.25, -0.125], [0.; 3])?;
        orb.unstuck_if_possible(|at| Some(if at == [0; 3] { &walls } else { &[] }));
        assert_eq!(orb.pos(), [-0.25, 0.25, -0.25]);
        Ok(())
    }

    #[test]
    fn unstuck_orb_keeps_shifted_origin_for_missing_and_over_budget_shapes() -> io::Result<()> {
        let from = [0.5, 0.94, 0.5];
        let mut orb = Orb::new(1, [1; 16], 3, from, [0.; 3])?;
        orb.unstuck_if_possible(|at| match at {
            [0, 0, 0] => Some(&[CUBE]),
            [1, 1, 1] => None,
            _ => Some(&[]),
        });
        assert_eq!(orb.pos(), from);
        orb.unstuck_if_possible(|at| {
            Some(if at == [0; 3] {
                &[CUBE; MAX_BOXES + 1]
            } else {
                &[]
            })
        });
        assert_eq!(orb.pos(), from);
        Ok(())
    }
}
