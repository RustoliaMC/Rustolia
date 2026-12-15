//! Pinned minecraft:enderman_holdable and its five nested block tags.
pub(crate) fn small_flower(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dandelion"
            | "minecraft:open_eyeblossom"
            | "minecraft:poppy"
            | "minecraft:blue_orchid"
            | "minecraft:allium"
            | "minecraft:azure_bluet"
            | "minecraft:red_tulip"
            | "minecraft:orange_tulip"
            | "minecraft:white_tulip"
            | "minecraft:pink_tulip"
            | "minecraft:oxeye_daisy"
            | "minecraft:cornflower"
            | "minecraft:lily_of_the_valley"
            | "minecraft:wither_rose"
            | "minecraft:torchflower"
            | "minecraft:closed_eyeblossom"
            | "minecraft:golden_dandelion"
    )
}

pub(crate) fn substrate(name: &str) -> bool {
    matches!(
        name,
        "minecraft:dirt"
            | "minecraft:coarse_dirt"
            | "minecraft:rooted_dirt"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:mycelium"
    )
}

pub(crate) fn holdable(name: &str) -> bool {
    small_flower(name)
        || substrate(name)
        || matches!(
            name,
            "minecraft:sand"
                | "minecraft:red_sand"
                | "minecraft:gravel"
                | "minecraft:brown_mushroom"
                | "minecraft:red_mushroom"
                | "minecraft:tnt"
                | "minecraft:cactus"
                | "minecraft:clay"
                | "minecraft:pumpkin"
                | "minecraft:carved_pumpkin"
                | "minecraft:melon"
                | "minecraft:crimson_fungus"
                | "minecraft:crimson_nylium"
                | "minecraft:crimson_roots"
                | "minecraft:warped_fungus"
                | "minecraft:warped_nylium"
                | "minecraft:warped_roots"
                | "minecraft:cactus_flower"
        )
}
