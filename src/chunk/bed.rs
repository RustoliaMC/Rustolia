//! In 26.3 AbstractBedBlock is a HorizontalDirectionalBlock. The two
//! palette states are the entire bed, with no accompanying block entity.
use super::{BlockState, ChunkData, DATA_VERSION};
use crate::nbt::Tag;

// Only the dyed beds may set a respawn point or become a villager's home.
const BEDS: [&str; 16] = [
    "minecraft:white_bed",
    "minecraft:orange_bed",
    "minecraft:magenta_bed",
    "minecraft:light_blue_bed",
    "minecraft:yellow_bed",
    "minecraft:lime_bed",
    "minecraft:pink_bed",
    "minecraft:gray_bed",
    "minecraft:light_gray_bed",
    "minecraft:cyan_bed",
    "minecraft:purple_bed",
    "minecraft:blue_bed",
    "minecraft:brown_bed",
    "minecraft:green_bed",
    "minecraft:red_bed",
    "minecraft:black_bed",
];

// Direction.fromYRot indexes the horizontal directions from south.
const DIRECTIONS: [(&str, i32, i32); 4] = [
    ("south", 0, 1),
    ("west", -1, 0),
    ("north", 0, -1),
    ("east", 1, 0),
];

fn plain(state: &BlockState) -> bool {
    match state.clone().into_tag() {
        Tag::String(_) => true,
        Tag::Compound(fields) => fields.len() == 1 + usize::from(state.properties().is_some()),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bed {
    pub foot: [i32; 3],
    pub head: [i32; 3],
    pub facing: &'static str,
    pub occupied: bool,
    pub id: &'static str,
}

impl Bed {
    pub(crate) const STRAW: &'static str = "minecraft:straw_bed";

    pub(crate) fn is_bed(id: &str) -> bool {
        BEDS.contains(&id)
    }

    pub(crate) fn is_pair(id: &str) -> bool {
        id == Self::STRAW || Self::is_bed(id)
    }

    pub(crate) fn straw(self) -> bool {
        self.id == Self::STRAW
    }

    fn materials() -> impl Iterator<Item = &'static str> {
        BEDS.into_iter().chain([Self::STRAW])
    }

    pub(crate) fn placement(id: &str, foot: [i32; 3], yaw: f32) -> Option<Self> {
        if !yaw.is_finite() {
            return None;
        }
        let id = Self::materials().find(|&name| name == id)?;
        let index = (f64::from(yaw) / 90. + 0.5).floor() as i32 & 3;
        Self::pair(id, foot, DIRECTIONS[index as usize], false, false)
    }

    fn pair(
        id: &'static str,
        pos @ [x, y, z]: [i32; 3],
        (facing, dx, dz): (&'static str, i32, i32),
        is_head: bool,
        occupied: bool,
    ) -> Option<Self> {
        let sign = if is_head { -1 } else { 1 };
        let other = [x.checked_add(sign * dx)?, y, z.checked_add(sign * dz)?];
        let (foot, head) = if is_head { (other, pos) } else { (pos, other) };
        Some(Self {
            foot,
            head,
            facing,
            occupied,
            id,
        })
    }

    pub(crate) fn from_half(pos: [i32; 3], state: &BlockState) -> Option<Self> {
        let id = Self::materials().find(|&name| *state.name() == name)?;
        if !plain(state) {
            return None;
        }
        // The bare ID encodes the north-facing, unoccupied foot. An
        // incomplete property map is never treated as that default.
        let Some(properties) = state.properties() else {
            return Self::pair(id, pos, DIRECTIONS[2], false, false);
        };
        if properties.len() != 3 {
            return None;
        }
        let facing = state.property("facing")?;
        let direction = DIRECTIONS
            .into_iter()
            .find(|&(name, _, _)| *facing == name)?;
        let head = match state.property("part")? {
            v if *v == "head" => true,
            v if *v == "foot" => false,
            _ => return None,
        };
        let occupied = match state.property("occupied")? {
            v if *v == "true" => true,
            v if *v == "false" => false,
            _ => return None,
        };
        Self::pair(id, pos, direction, head, occupied)
    }

    pub(crate) fn states(self) -> [BlockState; 2] {
        ["foot", "head"].map(|part| {
            BlockState::new(self.id)
                .with_property("facing", self.facing)
                .with_property("occupied", if self.occupied { "true" } else { "false" })
                .with_property("part", part)
        })
    }

    pub(crate) fn partner(self, pos: [i32; 3]) -> Option<[i32; 3]> {
        if pos == self.foot {
            Some(self.head)
        } else {
            (pos == self.head).then_some(self.foot)
        }
    }

    pub(crate) fn matches(self, pos: [i32; 3], state: &BlockState) -> bool {
        Self::from_half(pos, state) == Some(self)
    }
}

impl ChunkData {
    /// Check each half before staging a placement or removal. Never orphan
    /// even a packed entity or a foreign X/Z tag that Java folds into place.
    pub(crate) fn bed_space(&self, [x, y, z]: [i32; 3]) -> bool {
        self.data_version() == DATA_VERSION
            && self.block(x, y, z).is_some_and(plain)
            && self.block_entities().is_ok_and(|entries| {
                entries.iter().all(|tag| {
                    let Tag::Compound(fields) = tag else {
                        return false;
                    };
                    let (Some(&Tag::Int(bx)), Some(&Tag::Int(by)), Some(&Tag::Int(bz))) =
                        (fields.get("x"), fields.get("y"), fields.get("z"))
                    else {
                        return false;
                    };
                    [bx & 15, by, bz & 15] != [x & 15, y, z & 15]
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bed_halves_roundtrip_across_chunk_seams() {
        let foot = [-1, 64, 15];
        for id in BEDS {
            for (yaw, head) in [
                (-45., [-1, 64, 16]),
                (45., [-2, 64, 15]),
                (135., [-1, 64, 14]),
                (-90., [0, 64, 15]),
            ] {
                let bed = Bed::placement(id, foot, yaw).unwrap();
                let [a, b] = bed.states();
                assert_eq!(bed.partner(foot), Some(head));
                assert_eq!(bed.partner(head), Some(foot));
                assert!(bed.matches(foot, &a) && bed.matches(head, &b));
                assert!(!bed.matches(head, &a));
                assert!(!bed.matches(head, &b.with_property("occupied", "true")));
                assert_eq!(bed.matches(foot, &BlockState::new(id)), yaw == 135.);
            }
        }
        assert!(!Bed::is_bed("minecraft:straw_bed"));
        assert!(!Bed::is_bed("custom:red_bed"));
    }

    #[test]
    fn bed_space_protects_unexpected_block_entities() {
        let mut chunk = ChunkData::new_flat(
            crate::region::ChunkPos::new(0, 0),
            4,
            1,
            &[],
            "minecraft:plains",
        )
        .unwrap();
        let pos = [0, 64, 15];
        assert!(chunk.bed_space(pos));
        let stale = [
            ("x", Tag::Int(16)),
            ("y", Tag::Int(64)),
            ("z", Tag::Int(15)),
            (
                "LootTable",
                Tag::String("minecraft:chests/simple_dungeon".into()),
            ),
        ]
        .into_iter()
        .collect();
        std::sync::Arc::make_mut(&mut chunk.fields)
            .insert("block_entities", Tag::List(vec![Tag::Compound(stale)]));
        assert!(!chunk.bed_space(pos));
        assert!(chunk.bed_space([1, 64, 15]));
    }
}
