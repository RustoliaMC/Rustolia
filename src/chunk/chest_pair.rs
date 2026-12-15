//! ChestBlock's horizontal placement and neighbor rules. Storage order
//! always starts with the RIGHT half, even when the other half was clicked.
use super::BlockState;

const DIRECTIONS: [&str; 4] = ["north", "east", "south", "west"];
const OFFSETS: [[i32; 3]; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

pub(super) const TRAPPED: &str = "minecraft:trapped_chest";
const CHEST: &str = "minecraft:chest";
const COPPER: [[&str; 4]; 2] = [
    [
        "minecraft:copper_chest",
        "minecraft:exposed_copper_chest",
        "minecraft:weathered_copper_chest",
        "minecraft:oxidized_copper_chest",
    ],
    [
        "minecraft:waxed_copper_chest",
        "minecraft:waxed_exposed_copper_chest",
        "minecraft:waxed_weathered_copper_chest",
        "minecraft:waxed_oxidized_copper_chest",
    ],
];

fn finish(name: &str) -> Option<(usize, usize)> {
    if !name.ends_with("copper_chest") {
        return None;
    }
    let wax = usize::from(name.starts_with("minecraft:waxed_"));
    Some((wax, COPPER[wax].iter().position(|&entry| entry == name)?))
}

fn joined(item: &str, neighbor: &BlockState) -> Option<&'static str> {
    let other = ChestPair::material(neighbor)?;
    if matches!(item, CHEST | TRAPPED) {
        return (other == item).then_some(other);
    }
    let (wax, age) = finish(item)?;
    let (other_wax, other_age) = finish(other)?;
    // CopperChestBlock.getLeastOxidizedChestOfConnectedBlocks removes
    // mismatched wax and picks the younger state for both halves.
    Some(COPPER[wax & other_wax][age.min(other_age)])
}

fn facing(state: &BlockState) -> Option<usize> {
    match state.property("facing") {
        None => Some(0),
        Some(value) => DIRECTIONS.iter().position(|dir| *value == *dir),
    }
}

fn single(state: &BlockState) -> bool {
    state.property("type").is_none_or(|v| *v == "single")
}

fn neighbor(pos: [i32; 3], dir: usize) -> [i32; 3] {
    std::array::from_fn(|i| pos[i].wrapping_add(OFFSETS[dir][i]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChestPair {
    positions: [[i32; 3]; 2],
    facing: usize,
    // Include the exact block type in equality. Cached menu/transfer
    // snapshots must not match another finish or a wooden replacement.
    material: &'static str,
}

impl ChestPair {
    pub(crate) fn copper(name: &str) -> bool {
        finish(name).is_some()
    }

    pub(crate) fn named_variant(name: &str) -> bool {
        name == TRAPPED || Self::copper(name)
    }

    pub(crate) fn grid(self, paired: bool) -> super::StorageGrid {
        super::StorageGrid::chest_grid(self.material, paired)
    }

    pub(crate) fn material(state: &BlockState) -> Option<&'static str> {
        if *state.name() == CHEST {
            return Some(CHEST);
        }
        if state.name().as_utf16().last() != Some(&u16::from(b't')) {
            return None;
        }
        if *state.name() == TRAPPED {
            return Some(TRAPPED);
        }
        COPPER
            .iter()
            .flatten()
            .copied()
            .find(|&id| *state.name() == id)
    }

    pub(crate) fn hinge(name: &str) -> Option<&'static str> {
        if matches!(name, CHEST | TRAPPED) {
            return Some("chest");
        }
        Some(match finish(name)?.1 {
            2 => "copper_chest_weathered",
            3 => "copper_chest_oxidized",
            _ => "copper_chest",
        })
    }

    pub(crate) fn validates_join(self, item: &str, other: &BlockState) -> bool {
        joined(item, other) == Some(self.material)
    }

    /// Compute the candidate state before collision and placement events.
    /// Secondary use only connects to the block supporting the clicked face.
    pub fn placement(
        pos: [i32; 3],
        yaw: f32,
        face: [i32; 3],
        secondary: bool,
        waterlogged: bool,
        get: impl FnMut([i32; 3]) -> Option<BlockState>,
    ) -> BlockState {
        Self::placement_for(CHEST, pos, yaw, face, secondary, waterlogged, get)
    }

    pub(crate) fn placement_for(
        item: &str,
        pos: [i32; 3],
        yaw: f32,
        face: [i32; 3],
        secondary: bool,
        waterlogged: bool,
        mut get: impl FnMut([i32; 3]) -> Option<BlockState>,
    ) -> BlockState {
        let mut direction = ((yaw * 4. / 360. + 0.5).floor() as i32 & 3) as usize;
        let mut candidate = |dir| {
            let state = get(neighbor(pos, dir))?;
            single(&state).then_some((facing(&state)?, joined(item, &state)?))
        };
        let (kind, material) = if secondary {
            if let Some(clicked) = OFFSETS.iter().position(|v| *v == face)
                && let Some((other, name)) = candidate((clicked + 2) % 4)
                && (clicked ^ other) & 1 != 0
            {
                direction = other;
                (
                    if (direction + 1) % 4 == clicked {
                        "right"
                    } else {
                        "left"
                    },
                    name,
                )
            } else {
                ("single", item)
            }
        } else if let Some((other, name)) = candidate((direction + 1) % 4)
            && other == direction
        {
            ("left", name)
        } else if let Some((other, name)) = candidate((direction + 3) % 4)
            && other == direction
        {
            ("right", name)
        } else {
            ("single", item)
        };
        BlockState::new(material)
            .with_property("facing", DIRECTIONS[direction])
            .with_property("type", kind)
            .with_property("waterlogged", if waterlogged { "true" } else { "false" })
    }

    pub fn from_half(pos: [i32; 3], state: &BlockState) -> Option<Self> {
        let material = Self::material(state)?;
        let facing = facing(state)?;
        let positions = match state.property("type")? {
            v if *v == "right" => [pos, neighbor(pos, (facing + 3) % 4)],
            v if *v == "left" => [neighbor(pos, (facing + 1) % 4), pos],
            _ => return None,
        };
        Some(Self {
            positions,
            facing,
            material,
        })
    }

    pub fn positions(self) -> [[i32; 3]; 2] {
        self.positions
    }

    pub fn partner(self, pos: [i32; 3]) -> Option<[i32; 3]> {
        let index = self.positions.iter().position(|p| *p == pos)?;
        Some(self.positions[index ^ 1])
    }

    /// Validate the neighbor's current facing and type before changing it.
    /// A stale placement cannot take over a half of another double chest.
    pub fn update_partner(
        self,
        pos: [i32; 3],
        state: &BlockState,
        joining: bool,
    ) -> Option<BlockState> {
        let index = self.positions.iter().position(|p| *p == pos)?;
        let next = if joining {
            if !single(state)
                || facing(state) != Some(self.facing)
                || !self.validates_join(self.material, state)
            {
                return None;
            }
            ["right", "left"][index]
        } else {
            if Self::from_half(pos, state) != Some(self) {
                return None;
            }
            "single"
        };
        Some(
            state
                .clone()
                .with_name(self.material)
                .with_property("type", next),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_doubles_cannot_steal_each_others_halves() {
        let pos = [-1, 70, 512];
        let single = BlockState::new("minecraft:chest");
        let left = ChestPair::placement(pos, 0., [0, 1, 0], false, false, |_| Some(single.clone()));
        let pair = ChestPair::from_half(pos, &left).unwrap();
        let other = pair.partner(pos).unwrap();
        assert_eq!(other, [0, 70, 512]);
        let right = pair.update_partner(other, &single, true).unwrap();
        assert_eq!(ChestPair::from_half(other, &right), Some(pair));
        assert!(pair.update_partner(other, &right, true).is_none());
        assert!(pair.update_partner(pos, &right, false).is_none());
        let placed = ChestPair::placement([1, 70, 512], 0., [0, 1, 0], false, false, |_| {
            Some(right.clone())
        });
        assert!(super::single(&placed));
        assert!(
            pair.update_partner(other, &BlockState::new("minecraft:stone"), true)
                .is_none()
        );
    }
}
