use super::*;

impl Decorator {
    pub(super) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        logs: &[Pos],
        leaves: &[Pos],
        decorations: &mut HashSet<Pos>,
    ) {
        let Some(&first) = logs.first() else { return };
        match self {
            Self::Propagule {
                probability,
                states,
            } => {
                crate::terrain::trees::mangrove::propagules(
                    leaves,
                    random,
                    *probability,
                    |pos @ [x, y, z], random| {
                        if !grid.air(pos) || !grid.air([x, y - 1, z]) {
                            return false;
                        }
                        grid.set(pos, states[random.next_bounded(5) as usize]);
                        decorations.insert(pos);
                        true
                    },
                );
            }
            Self::Heart { probability, state } => {
                if random.next_float() >= *probability {
                    return;
                }
                let mut sites = logs.to_vec();
                shuffle(&mut sites, random);
                let Some(pos) = sites.into_iter().find(|&p| {
                    (0..3).all(|axis| {
                        [-1, 1].into_iter().all(|delta| {
                            let mut side = p;
                            side[axis] += delta;
                            tree.info(grid, side).log
                        })
                    })
                }) else {
                    return;
                };
                grid.set(pos, *state);
                decorations.insert(pos);
                // A natural dormant heart has no linked creaking UUID yet.
                // Its remaining payload is the default block entity metadata.
                use crate::nbt::{Compound, Tag};
                let block = "minecraft:creaking_heart";
                let mut data = Compound::new();
                data.insert("id", Tag::String(block.into()));
                data.insert("components", Tag::Compound(Compound::new()));
                for (key, n) in ["x", "y", "z"].into_iter().zip(pos) {
                    data.insert(key, Tag::Int(n));
                }
                grid.room_entities.retain(|e| e.pos != pos);
                grid.room_entities.push(TemplateBlockEntity {
                    pos,
                    block: block.into(),
                    data,
                });
            }
            Self::PaleMoss(moss) => moss.place(tree, grid, random, logs, leaves, decorations),
            Self::Shelf(shelf) => shelf.place(grid, random, logs, |pos| {
                decorations.insert(pos);
            }),
            Self::LeafVine(probability) => {
                tree.leaf_vines(grid, random, leaves, *probability, decorations)
            }
            Self::TrunkVine => {
                for &[x, y, z] in logs {
                    for (i, [dx, dz]) in [[-1, 0], [1, 0], [0, -1], [0, 1]].into_iter().enumerate()
                    {
                        let pos = [x + dx, y, z + dz];
                        if random.next_bounded(3) > 0 && grid.air(pos) {
                            grid.set(pos, tree.vines[i]);
                            decorations.insert(pos);
                        }
                    }
                }
            }
            Self::Cocoa {
                probability,
                states,
            } => {
                if random.next_float() >= *probability {
                    return;
                }
                for &[x, y, z] in logs.iter().take_while(|p| p[1] - first[1] <= 2) {
                    // Face the fruit toward the trunk in Plane.HORIZONTAL order.
                    for (ages, [dx, dz]) in states.iter().zip([[0, -1], [1, 0], [0, 1], [-1, 0]]) {
                        let pos = [x - dx, y, z - dz];
                        if random.next_float() <= 0.25 && grid.air(pos) {
                            grid.set(pos, ages[random.next_bounded(3) as usize]);
                            decorations.insert(pos);
                        }
                    }
                }
            }
            Self::Podzol {
                replaceable,
                snow,
                states,
            } => {
                crate::terrain::trees::giant::alter_ground(logs, random, |pos @ [x, y, z], dy| {
                    let block = grid.state(pos).block;
                    if replaceable.contains(&block) {
                        let snowy = snow.contains(&grid.state([x, y + 1, z]).block);
                        grid.set(pos, states[usize::from(snowy)]);
                        decorations.insert(pos);
                        return true;
                    }
                    dy < 0 && !grid.air(pos)
                });
            }
            Self::Bees { probability, state } => {
                if let Some(pos) = GeneratedNest::site(
                    logs,
                    leaves.first().map(|leaf| leaf[1]),
                    *probability,
                    |p| grid.air(p),
                    random,
                ) {
                    grid.set(pos, *state);
                    decorations.insert(pos);
                    grid.nests.push(GeneratedNest::populate(pos, random));
                }
            }
            Self::Ground {
                tries,
                radius,
                provider,
            } => {
                let mut low = first;
                let mut high = first;
                for pos in logs.iter().take_while(|p| p[1] == first[1]) {
                    for i in [0, 2] {
                        low[i] = low[i].min(pos[i]);
                        high[i] = high[i].max(pos[i]);
                    }
                }
                for _ in 0..*tries {
                    let [x, y, z]: Pos = std::array::from_fn(|i| {
                        random.next_int_inclusive(low[i] - radius[i], high[i] + radius[i])
                    });
                    let above = [x, y + 1, z];
                    if (grid.air(above) || tree.info(grid, above).vine)
                        && tree.info(grid, [x, y, z]).solid_render
                        && PlantMap::WithoutLeaves
                            .top(grid, x, z)
                            .is_none_or(|p| p[1] <= y + 1)
                    {
                        grid.set(above, provider.sample(above, random).state);
                        decorations.insert(above);
                    }
                }
            }
        }
    }
}
