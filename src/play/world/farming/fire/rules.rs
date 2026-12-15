//! FireBlock.bootStrap registers per-block ignition and burnout odds.
use super::*;
use crate::nbt::NbtString;
use std::sync::LazyLock;

// Use the palette's UTF-16 keys directly. Only bootstrap builds names.
static ODDS: LazyLock<HashMap<NbtString, (u32, u32)>> = LazyLock::new(|| {
    let mut odds = HashMap::with_capacity(254);
    let mut set = |name: &str, ignite, burn| {
        odds.insert(format!("minecraft:{name}").into(), (ignite, burn));
    };
    for wood in [
        "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "pale_oak", "poplar",
        "mangrove", "bamboo",
    ] {
        for part in ["planks", "slab", "fence_gate", "fence", "stairs"] {
            set(&format!("{wood}_{part}"), 5, 20);
        }
        set(&format!("{wood}_shelf"), 30, 20);
        if wood == "bamboo" {
            continue;
        }
        for part in ["log", "wood"] {
            set(&format!("{wood}_{part}"), 5, 5);
            set(&format!("stripped_{wood}_{part}"), 5, 5);
        }
        if wood != "poplar" {
            set(&format!("{wood}_leaves"), 30, 60);
        }
    }
    for color in crate::player_data::DYE_COLORS {
        for part in ["wool", "wool_stairs", "wool_slab"] {
            set(&format!("{color}_{part}"), 30, 60);
        }
        set(&format!("{color}_carpet"), 60, 20);
    }
    for name in [
        "bamboo_mosaic",
        "bamboo_mosaic_slab",
        "bamboo_mosaic_stairs",
        "mangrove_roots",
        "composter",
        "beehive",
    ] {
        set(name, 5, 20);
    }
    for name in ["bamboo_block", "stripped_bamboo_block", "coal_block"] {
        set(name, 5, 5);
    }
    for name in [
        "red_poplar_leaves",
        "orange_poplar_leaves",
        "yellow_poplar_leaves",
        "azalea_leaves",
        "flowering_azalea_leaves",
        "dried_kelp_block",
        "azalea",
        "flowering_azalea",
        "hanging_roots",
        "straw_bed",
    ] {
        set(name, 30, 60);
    }
    for name in [
        "short_grass",
        "fern",
        "dead_bush",
        "short_dry_grass",
        "tall_dry_grass",
        "sunflower",
        "lilac",
        "rose_bush",
        "peony",
        "red_shrub",
        "tall_grass",
        "large_fern",
        "dandelion",
        "golden_dandelion",
        "poppy",
        "open_eyeblossom",
        "closed_eyeblossom",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "red_tulip",
        "orange_tulip",
        "white_tulip",
        "pink_tulip",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "torchflower",
        "pitcher_plant",
        "wither_rose",
        "pink_petals",
        "wildflowers",
        "leaf_litter",
        "cactus_flower",
        "sweet_berry_bush",
        "spore_blossom",
        "big_dripleaf",
        "big_dripleaf_stem",
        "small_dripleaf",
        "firefly_bush",
        "bush",
    ] {
        set(name, 60, 100);
    }
    for name in ["bookshelf", "lectern", "bee_nest"] {
        set(name, 30, 20);
    }
    for name in ["tnt", "vine", "glow_lichen"] {
        set(name, 15, 100);
    }
    for name in ["pale_moss_block", "pale_moss_carpet", "pale_hanging_moss"] {
        set(name, 5, 100);
    }
    set("bamboo", 60, 60);
    set("scaffolding", 60, 60);
    set("cave_vines", 15, 60);
    set("cave_vines_plant", 15, 60);
    set("hay_block", 60, 20);
    set("target", 15, 20);
    odds
});

fn odds(state: &BlockState) -> (u32, u32) {
    match ODDS.get(state.name()) {
        Some(&pair) if state.property("waterlogged").is_none_or(|v| *v != "true") => pair,
        _ => (0, 0),
    }
}

pub(super) fn ignite(state: &BlockState) -> u32 {
    odds(state).0
}

pub(super) fn burn(state: &BlockState) -> u32 {
    odds(state).1
}

// Both pinned tags have two members. Check the names directly instead of
// rescanning the registry's UPDATE_TAGS packet on every scheduled tick.
pub(super) fn infinite(_registry: &RegistrySnapshot, state: &BlockState) -> bool {
    *state.name() == "minecraft:netherrack" || *state.name() == "minecraft:magma_block"
}

pub(super) fn soul(_registry: &RegistrySnapshot, state: &BlockState) -> bool {
    *state.name() == "minecraft:soul_sand" || *state.name() == "minecraft:soul_soil"
}

pub(super) fn sturdy(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    // isFaceSturdy(UP) uses SupportType.FULL. UP has 3D data value 1.
    registry
        .chunk_metadata(state)
        .is_some_and(|meta| meta.sturdy_faces & 2 != 0)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_odds_and_overworld_support_tags() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let infinite_ids = registry
        .tag_ids("minecraft:block", "minecraft:infiniburn_overworld")?
        .unwrap();
    let soul_ids = registry
        .tag_ids("minecraft:block", "minecraft:soul_fire_base_blocks")?
        .unwrap();
    let mut count = 0;
    for (id, name) in registry
        .entries("minecraft:block")
        .unwrap()
        .iter()
        .enumerate()
    {
        let state = BlockState::new(name.as_str());
        assert_eq!(
            infinite(&registry, &state),
            infinite_ids.contains(&(id as u32)),
            "{name}"
        );
        assert_eq!(
            soul(&registry, &state),
            soul_ids.contains(&(id as u32)),
            "{name}"
        );
        count += usize::from(ignite(&state) > 0 && burn(&state) > 0);
    }
    assert_eq!(count, 254);
    assert_eq!(ODDS.len(), count);
    let slab = BlockState::new("minecraft:lime_wool_slab")
        .with_property("type", "top")
        .with_property("waterlogged", "false");
    assert_eq!(odds(&slab), (30, 60));
    assert!(sturdy(&registry, &slab));
    assert!(!sturdy(
        &registry,
        &slab.clone().with_property("type", "bottom")
    ));
    assert_eq!(odds(&slab.with_property("waterlogged", "true")), (0, 0));
    Ok(())
}
