//! NetherFungusBlock uses a planted HugeFungusFeature. Capture it just
//! like an ordinary tree, including the original cells cleared for drops.
use super::*;
use crate::terrain::fungus::{Part, Site, grow};

struct Fungus<'a, 'sim> {
    tree: Capture<'a, 'sim>,
    destroyed: Vec<Pos>,
}

// TreeFeatures.stemReplaceableBlocks additionally allows these non-
// replaceable plants in the stem only. Neither cap nor vines use this list.
fn stem_target(id: &str) -> bool {
    is_sapling(id)
        || matches!(
            id.strip_prefix("minecraft:").unwrap_or(""),
            "mangrove_propagule"
                | "dandelion"
                | "torchflower"
                | "poppy"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "red_tulip"
                | "orange_tulip"
                | "white_tulip"
                | "pink_tulip"
                | "oxeye_daisy"
                | "cornflower"
                | "wither_rose"
                | "lily_of_the_valley"
                | "brown_mushroom"
                | "red_mushroom"
                | "wheat"
                | "sugar_cane"
                | "attached_pumpkin_stem"
                | "attached_melon_stem"
                | "pumpkin_stem"
                | "melon_stem"
                | "lily_pad"
                | "nether_wart"
                | "cocoa"
                | "carrots"
                | "potatoes"
                | "chorus_plant"
                | "chorus_flower"
                | "torchflower_crop"
                | "pitcher_crop"
                | "beetroots"
                | "sweet_berry_bush"
                | "warped_fungus"
                | "crimson_fungus"
                | "weeping_vines"
                | "weeping_vines_plant"
                | "twisting_vines"
                | "twisting_vines_plant"
                | "cave_vines"
                | "cave_vines_plant"
                | "spore_blossom"
                | "azalea"
                | "flowering_azalea"
                | "moss_carpet"
                | "pink_petals"
                | "wildflowers"
                | "big_dripleaf"
                | "big_dripleaf_stem"
                | "small_dripleaf"
        )
}

impl Site for Fungus<'_, '_> {
    fn replace(&mut self, pos: Pos, stem: bool) -> bool {
        if !self
            .tree
            .patch
            .sim
            .dimension
            .build_range()
            .contains(&pos[1])
        {
            return false;
        }
        let Some(old) = self.tree.block(pos) else {
            return false;
        };
        let Some(meta) = self.tree.patch.registry.chunk_metadata(old) else {
            return false;
        };
        if meta.has_block_entity
            || !(meta.is_air
                || meta.replaceable
                || stem && stem_target(&old.name().to_string_lossy()))
        {
            return false;
        }
        // The origin was cleared with setBlock, not destroyBlock. A later
        // pass over the same position must never drop that original fungus.
        if !meta.is_air && !self.air(offset(pos, 0)) {
            if !self.tree.indices.contains_key(&pos) {
                self.destroyed.push(pos);
            }
            if !meta.has_fluid {
                self.tree.set(pos, BlockState::new("minecraft:air"));
            }
        }
        true
    }

    fn hat(&self, pos: Pos) -> bool {
        self.tree
            .block(pos)
            .is_some_and(|s| s.name() == self.tree.leaves[0].name())
    }

    fn air(&self, pos: Pos) -> bool {
        self.tree
            .block(pos)
            .is_some_and(|s| self.tree.patch.registry.is_air(s))
    }

    fn place(&mut self, pos: Pos, part: Part) {
        let next = match part {
            Part::Air => BlockState::new("minecraft:air"),
            Part::Stem => self.tree.logs[1].clone(),
            Part::Hat => self.tree.leaves[0].clone(),
            Part::Light => self.tree.leaves[1].clone(),
            Part::Vine => BlockState::new("minecraft:weeping_vines_plant"),
            Part::Tip(age) => {
                BlockState::new("minecraft:weeping_vines").with_property("age", age.to_string())
            }
        };
        self.tree.set(pos, next);
    }
}

pub(in crate::play::world::farming) fn fertilize_fungus(
    patch: &mut Patch<'_>,
    pos: Pos,
    crimson: bool,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let (base, stem, cap, feature) = if crimson {
        (
            "minecraft:crimson_nylium",
            "minecraft:crimson_stem",
            "minecraft:nether_wart_block",
            "minecraft:crimson_fungus_planted",
        )
    } else {
        (
            "minecraft:warped_nylium",
            "minecraft:warped_stem",
            "minecraft:warped_wart_block",
            "minecraft:warped_fungus_planted",
        )
    };
    if !patch.sim.dimension.build_range().contains(&(pos[1] + 1))
        || !patch
            .block(offset(pos, 0))
            .is_some_and(|s| *s.name() == base)
    {
        return Ok(false);
    }
    if f64::from(random.next_float()) >= 0.4 {
        return Ok(true);
    }
    let tree = Capture::with_palette(
        patch,
        false,
        ["x", "y", "z"].map(|axis| BlockState::new(stem).with_property("axis", axis)),
        [
            BlockState::new(cap),
            BlockState::new("minecraft:shroomlight"),
        ],
    );
    let mut fungus = Fungus {
        tree,
        destroyed: Vec::new(),
    };
    grow(&mut fungus, random, pos, crimson, None);
    if !fungus.tree.writable() {
        return Ok(false);
    }
    let changes = fungus.tree.changes;
    let destroyed = fungus.destroyed;
    let used = patch.grow_tree(pos, feature, changes, true)?;
    if let Some(tree) = &mut patch.pending_tree {
        tree.destroyed = destroyed;
    }
    Ok(used)
}
