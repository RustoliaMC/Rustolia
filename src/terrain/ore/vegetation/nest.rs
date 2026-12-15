//! Bee nests produced by the vanilla beehive tree decorator.
use crate::nbt::{Compound, Tag};
use crate::random::RandomSource;
use crate::terrain::trees::Pos;

/// Position and generated occupants in insertion order. Coordinates are
/// absolute block positions and ticks are initial elapsed time in the hive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedNest {
    pub pos: [i32; 3],
    pub ticks_in_hive: Vec<i32>,
}

impl GeneratedNest {
    /// BeehiveDecorator receives trunks in TreeDecorator.Context order.
    /// A captured sapling defers the occupant draws until block placement.
    pub(crate) fn site(
        logs: &[Pos],
        lowest_leaf: Option<i32>,
        probability: f32,
        air: impl Fn(Pos) -> bool,
        random: &mut impl RandomSource,
    ) -> Option<Pos> {
        let first = logs.first()?[1];
        if random.next_float() >= probability {
            return None;
        }
        let y = match lowest_leaf {
            Some(leaf) => (leaf - 1).max(first + 1),
            None => (first + 1 + random.next_bounded(3)).min(logs.last()?[1]),
        };
        // The horizontal plane starts north, which is excluded for a
        // south-facing nest. Retain repeated sites until after shuffling.
        let mut sites = Vec::new();
        for &[x, ly, z] in logs {
            if ly == y {
                sites.extend([[x + 1, y, z], [x, y, z + 1], [x - 1, y, z]]);
            }
        }
        for i in (1..sites.len()).rev() {
            sites.swap(i, random.next_bounded(i as i32 + 1) as usize);
        }
        sites
            .into_iter()
            .find(|&[x, y, z]| air([x, y, z]) && air([x, y, z + 1]))
    }

    pub(crate) fn populate(pos: Pos, random: &mut impl RandomSource) -> Self {
        let ticks_in_hive = (0..2 + random.next_bounded(2))
            .map(|_| random.next_bounded(599))
            .collect();
        Self { pos, ticks_in_hive }
    }

    /// Canvas `BeehiveBlockEntity.saveWithFullMetadata` for a freshly
    /// generated nest. The block entity ID is shared with crafted beehives.
    pub fn to_nbt(&self) -> Compound {
        let [x, y, z] = self.pos;
        let bees = self.ticks_in_hive.iter().map(|&elapsed| {
            let mut entity = Compound::new();
            entity.insert("id", Tag::String("minecraft:bee".into()));
            let mut bee = Compound::new();
            bee.insert("entity_data", Tag::Compound(entity));
            bee.insert("min_ticks_in_hive", Tag::Int(600));
            bee.insert("ticks_in_hive", Tag::Int(elapsed));
            Tag::Compound(bee)
        });
        let mut nest = Compound::new();
        nest.insert("z", Tag::Int(z));
        nest.insert("id", Tag::String("minecraft:beehive".into()));
        nest.insert("y", Tag::Int(y));
        nest.insert("x", Tag::Int(x));
        nest.insert("bees", Tag::List(bees.collect()));
        nest.insert("components", Tag::Compound(Compound::new()));
        nest.insert("Bukkit.MaxEntities", Tag::Int(3));
        nest
    }
}
