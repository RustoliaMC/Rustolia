//! Mangrove propagules have separate hanging age and rooted growth stage.
//! Both tree sizes use the same geometry as the terrain generator.
use super::*;
use crate::terrain::{
    GeneratedNest,
    trees::mangrove::{self, Site},
};

pub(in crate::play::world::farming) const ID: &str = "minecraft:mangrove_propagule";

pub(in crate::play::world::farming) fn propagule(hanging: bool, age: i32, wet: bool) -> BlockState {
    BlockState::new(ID)
        .with_property("hanging", hanging.to_string())
        .with_property("age", age.to_string())
        .with_property("stage", "0")
        .with_property("waterlogged", wet.to_string())
}

pub(super) fn advance(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    meal: bool,
) -> io::Result<bool> {
    let wet = state.property("waterlogged").is_some_and(|p| *p == "true");
    let age = state
        .property("age")
        .and_then(|v| v.to_string_lossy().parse().ok())
        .unwrap_or(0);
    if state.property("hanging").is_some_and(|h| *h == "true") {
        return if age < 4 {
            patch.set(pos, propagule(true, age + 1, wet))
        } else {
            Ok(false)
        };
    }
    let pass = if meal {
        f64::from(random.next_float()) < 0.45
    } else {
        random.next_float() < 1.0 / 7.0
    };
    if !pass {
        return Ok(true);
    }
    if !state.property("stage").is_some_and(|s| *s == "1") {
        return patch.set(pos, propagule(false, age, wet).with_property("stage", "1"));
    }
    let tall = random.next_bounded(100) >= 15;
    let feature = if tall {
        "minecraft:tall_mangrove"
    } else {
        "minecraft:mangrove"
    };
    let mut tree = Capture::new(patch, "mangrove", false);
    tree.set(
        pos,
        if wet {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        },
    );
    let mut decorations = HashSet::new();
    let Some((mut trunks, mut leaves)) =
        mangrove::grow(&mut tree, tall, random, pos, &mut decorations)
    else {
        return if tree.writable() {
            patch.grow_tree(pos, feature, vec![(pos, state.clone())], true)
        } else {
            Ok(false)
        };
    };
    let mut distinct = HashSet::new();
    leaves.retain(|p| distinct.insert(*p));
    if !trunks.is_empty() {
        jungle::decorate(&mut tree, &[], &leaves, random, &mut decorations, 0.125);
        trees::decorator_order(&mut leaves);
        mangrove::propagules(&leaves, random, 0.14, |p, random| {
            if ![p, offset(p, 0)]
                .into_iter()
                .all(|at| tree.info(at).is_some_and(|s| s.air))
            {
                return false;
            }
            tree.set(p, propagule(true, random.next_bounded(5), false));
            decorations.insert(p);
            true
        });
        distinct.clear();
        trunks.retain(|p| distinct.insert(*p));
        trees::decorator_order(&mut trunks);
        if let Some(at) = GeneratedNest::site(
            &trunks,
            leaves.first().map(|p| p[1]),
            0.01,
            |p| tree.info(p).is_some_and(|s| s.air),
            random,
        ) {
            tree.set(
                at,
                BlockState::new("minecraft:bee_nest")
                    .with_property("facing", "south")
                    .with_property("honey_level", "0"),
            );
            decorations.insert(at);
        }
    }
    let (low, high, visited) = trees::distances(&mut tree, &trunks, &leaves, decorations);
    edges::repair(&mut tree, low, high, &visited);
    if !tree.writable() {
        return Ok(false);
    }
    let changes = tree.changes;
    patch.grow_tree(pos, feature, changes, false)
}

impl Site for Capture<'_, '_> {
    fn build_range(&self) -> std::ops::Range<i32> {
        self.patch.sim.dimension.build_range()
    }
    fn trunk_clear(&self, p: Pos) -> bool {
        self.info(p)
            .is_some_and(|s| s.replaceable || s.log || s.mangrove_log)
    }
    fn root_ok(&self, p: Pos) -> bool {
        self.info(p)
            .is_some_and(|s| s.replaceable || s.mangrove_root)
    }
    fn place_log(&mut self, p: Pos) -> bool {
        if !self
            .info(p)
            .is_some_and(|s| s.replaceable || s.mangrove_log)
        {
            return false;
        }
        self.log(p, 1);
        true
    }
    fn root(&mut self, p: Pos, random: &mut impl RandomSource, roots: &mut HashSet<Pos>) {
        if self.block(p).is_some_and(|b| {
            *b.name() == "minecraft:mud" || *b.name() == "minecraft:muddy_mangrove_roots"
        }) {
            self.set(
                p,
                BlockState::new("minecraft:muddy_mangrove_roots").with_property("axis", "y"),
            );
            roots.insert(p);
        } else if self.root_ok(p) {
            let wet = self.info(p).is_some_and(|m| m.water);
            self.set(
                p,
                BlockState::new("minecraft:mangrove_roots")
                    .with_property("waterlogged", wet.to_string()),
            );
            roots.insert(p);
            let above = offset(p, 1);
            if random.next_float() < 0.5 && self.info(above).is_some_and(|s| s.air) {
                self.set(above, BlockState::new("minecraft:moss_carpet"));
                roots.insert(above);
            }
        }
    }
    fn leaf(&mut self, p: Pos) -> bool {
        TreeWorld::leaf(self, p)
    }
}
