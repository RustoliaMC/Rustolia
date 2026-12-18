//! Wall arms depend on both the adjacent face and the shape one block above.
use super::*;
use crate::chunk::BlockState as Placed;

pub(crate) fn supports(name: &str) -> bool {
    name.starts_with("minecraft:") && name.ends_with("_wall")
}

fn connects(registry: &RegistrySnapshot, id: u32, side: usize) -> Option<bool> {
    let state = registry.block_state(id)?;
    let name = state.name.as_str();
    if supports(name)
        || name.ends_with("_bars")
        || name.ends_with("_glass_pane")
        || name == "minecraft:glass_pane"
    {
        return Some(true);
    }
    if name.ends_with("_fence_gate") {
        return Some(gate::connects(state, side));
    }
    if name.ends_with("_leaves")
        || name.ends_with("shulker_box")
        || matches!(
            name,
            "minecraft:barrier"
                | "minecraft:carved_pumpkin"
                | "minecraft:jack_o_lantern"
                | "minecraft:melon"
                | "minecraft:pumpkin"
        )
    {
        return Some(false);
    }
    let meta = registry.block_metadata(id)?;
    Some(meta.sturdy_faces & (1 << (side ^ 1)) != 0 || meta.full_collision && meta.legacy_solid)
}

fn post_override(name: &str) -> bool {
    name.ends_with("_pressure_plate")
        || name.ends_with("_banner")
        || name.ends_with("_sign") && !name.ends_with("_hanging_sign")
        || matches!(
            name,
            "minecraft:torch"
                | "minecraft:soul_torch"
                | "minecraft:redstone_torch"
                | "minecraft:copper_torch"
                | "minecraft:tripwire"
                | "minecraft:cactus_flower"
                | "minecraft:red_mushroom"
                | "minecraft:brown_mushroom"
        )
}

pub(crate) fn shape(
    registry: &RegistrySnapshot,
    name: &str,
    wet: bool,
    previous: Option<&BlockState>,
    mut read: impl FnMut(usize) -> Option<u32>,
) -> Option<Placed> {
    // The build ceiling has no cell above it.
    let top = read(1).or_else(|| registry.default_block_state("minecraft:air"))?;
    let above = registry.block_state(top)?;
    let full =
        registry.block_metadata(top)?.full_collision || above.name == "minecraft:honey_block";
    let wall = supports(&above.name);
    let gate = above.name.ends_with("_fence_gate") && prop(above, "open") == "false";
    let arms = fence::supports(&above.name);
    let mut state = Placed::new(name).with_property("waterlogged", boolean(wet));
    let mut connected = [false; 4];
    let mut tall = false;
    for (i, arm) in connected.iter_mut().enumerate() {
        let side = i + 2;
        let key = NAMES[side];
        // Retain the connection across unloaded seams during updates.
        *arm = match read(side) {
            Some(id) => connects(registry, id, side)?,
            None => prop(previous?, key) != "none",
        };
        let height = if !*arm {
            "none"
        } else if full
            || wall && prop(above, key) != "none"
            || arms && prop(above, key) == "true"
            || gate && gate::connects(above, side)
        {
            tall = true;
            "tall"
        } else {
            "low"
        };
        state = state.with_property(key, height);
    }
    let [n, s, w, e] = connected;
    // A symmetric cross, like a straight run, can omit its center post.
    let up = n != s
        || w != e
        || !(n || w)
        || !tall && post_override(&above.name)
        || wall && prop(above, "up") == "true"
        || gate && n != w && !gate::connects(above, if n { 2 } else { 4 });
    Some(state.with_property("up", boolean(up)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk_wire::ChunkIds;
    use crate::redstone::chain::{Action, Effect};

    #[test]
    fn straight_run_and_corner_with_partial_cover() {
        let wall = "minecraft:brick_wall";
        let r =
            crate::registry::terrain_registry(&[wall, "minecraft:honey_block", "minecraft:torch"]);
        let id = |name: &str| r.default_block_state(name).unwrap();
        let make = |above: &str, arms: &[usize]| {
            shape(&r, wall, true, None, |d| {
                Some(id(if d == 1 {
                    above
                } else if arms.contains(&d) {
                    wall
                } else {
                    "minecraft:air"
                }))
            })
            .unwrap()
        };
        let line = make("minecraft:air", &[2, 3]);
        assert_eq!(*line.property("north").unwrap(), "low");
        assert_eq!(*line.property("east").unwrap(), "none");
        assert_eq!(*line.property("up").unwrap(), "false");
        let corner = make("minecraft:honey_block", &[3, 4]);
        assert_eq!(*corner.property("west").unwrap(), "tall");
        assert_eq!(*corner.property("up").unwrap(), "true");
        let torch = make("minecraft:torch", &[4, 5]);
        assert_eq!(*torch.property("up").unwrap(), "true");
        assert_eq!(*torch.property("waterlogged").unwrap(), "true");
    }

    #[test]
    #[ignore = "requires vanilla registry snapshot"]
    fn wall_connections_heights_and_posts() -> std::io::Result<()> {
        let r = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let id = |name: &str| r.default_block_state(name).unwrap();
        let air = id("minecraft:air");
        let stone = id("minecraft:stone");
        let wall = "minecraft:cobblestone_wall";
        let make = |name: &str, top, sides: [u32; 4]| {
            let block = shape(&r, name, true, None, |d| {
                Some(if d == 1 { top } else { sides[d - 2] })
            })
            .unwrap();
            let state = r.block_state(r.block_id(&block).unwrap()).unwrap();
            assert_eq!(state.name, name);
            assert_eq!(prop(state, "waterlogged"), "true");
            state
        };
        for name in r
            .entries("minecraft:block")
            .unwrap()
            .iter()
            .filter(|name| supports(name))
        {
            let lone = make(name, air, [air; 4]);
            assert_eq!(prop(lone, "up"), "true");
            let line = make(name, air, [id(wall), stone, air, air]);
            assert_eq!(
                [2, 3, 4, 5, 1].map(|i| prop(line, NAMES[i])),
                ["low", "low", "none", "none", "false"]
            );
        }
        let ew = [
            air,
            air,
            id("minecraft:iron_bars"),
            id("minecraft:glass_pane"),
        ];
        let capped = make(wall, stone, ew);
        assert_eq!(
            [
                prop(capped, "west"),
                prop(capped, "east"),
                prop(capped, "up")
            ],
            ["tall", "tall", "false"]
        );
        let upper = shape(&r, wall, false, None, |d| {
            Some(if d == 4 { stone } else { air })
        })
        .unwrap();
        let stacked = make(wall, r.block_id(&upper).unwrap(), ew);
        assert_eq!(
            [
                prop(stacked, "west"),
                prop(stacked, "east"),
                prop(stacked, "up")
            ],
            ["tall", "low", "true"]
        );
        assert_eq!(prop(make(wall, id("minecraft:torch"), ew), "up"), "true");
        assert_eq!(prop(make(wall, air, [stone; 4]), "up"), "false");
        assert_eq!(
            prop(make(wall, air, [stone, air, air, stone]), "up"),
            "true"
        );
        let gate = r
            .resolve_block_state_id("minecraft:oak_fence_gate", &[("facing", "north")])
            .unwrap();
        let gates = make(wall, air, [gate; 4]);
        assert_eq!([prop(gates, "north"), prop(gates, "east")], ["none", "low"]);
        for name in [
            "oak_leaves",
            "barrier",
            "melon",
            "pumpkin",
            "shulker_box",
            "oak_fence",
        ] {
            assert!(!connects(&r, id(&format!("minecraft:{name}")), 2).unwrap());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires vanilla registry snapshot"]
    fn shape_notifications_recompute_walls_and_mushrooms() -> std::io::Result<()> {
        let r = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let at = [4, 64, 4];
        let air = r.default_block_state("minecraft:air").unwrap();
        let stone = r.default_block_state("minecraft:stone").unwrap();
        let update = |id, side, neighbor, north| {
            let changed = offset(at, side);
            let view = Signals {
                registry: &r,
                read: &|p| {
                    Some(if p == at {
                        id
                    } else if p == changed {
                        neighbor
                    } else if p == offset(at, 2) {
                        north
                    } else {
                        air
                    })
                },
                analog: &|_| Some(0),
                disabled: false,
            };
            let batch = view.propagate(&[Action::Shape(changed)], 512, &mut |_, _, _, _| panic!());
            if prop(r.block_state(id).unwrap(), "waterlogged") == "true" {
                assert!(batch.effects.contains(&Effect::TrapdoorWater(at)));
            }
            batch.states[&at]
        };
        let wall = r
            .resolve_block_state_id("minecraft:brick_wall", &[("waterlogged", "true")])
            .unwrap();
        let low = update(wall, 2, stone, air);
        let tall = update(low, 1, stone, stone);
        assert_eq!(prop(r.block_state(tall).unwrap(), "north"), "tall");
        assert_eq!(update(tall, 1, air, stone), low);
        assert_eq!(update(low, 2, air, air), wall);
        let stem = r.default_block_state("minecraft:mushroom_stem").unwrap();
        for (d, &name) in NAMES.iter().enumerate() {
            let joined = update(stem, d, stem, air);
            assert_eq!(prop(r.block_state(joined).unwrap(), name), "false");
            assert_eq!(update(joined, d, air, air), stem);
        }
        Ok(())
    }
}
