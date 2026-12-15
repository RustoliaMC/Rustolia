//! Tag recipes from Paper 1f0289c0. Registry-backed tags resolve against the caller’s data packs.

use super::{NamespacedKey, Operation, Operation::*, TagRegistry::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialTags {
    Arrows,
    Beds,
    Buckets,
    Coals,
    CobblestoneWalls,
    Cobblestones,
    Concretes,
    ConcretePowder,
    CookedFish,
    Doors,
    Dyes,
    FenceGates,
    Fences,
    FishBuckets,
    Glass,
    GlassPanes,
    GlazedTerracotta,
    StainedTerracotta,
    Terracotta,
    GoldenApples,
    HorseArmors,
    InfestedBlocks,
    MushroomBlocks,
    Mushrooms,
    MusicDiscs,
    Ores,
    Pistons,
    Potatoes,
    PressurePlates,
    Prismarine,
    PrismarineSlabs,
    PrismarineStairs,
    Pumpkins,
    QuartzBlocks,
    RawFish,
    RedSandstones,
    Sandstones,
    Sponges,
    ShulkerBoxes,
    Skulls,
    SpawnEggs,
    StainedGlass,
    StainedGlassPanes,
    Trapdoors,
    WoodenDoors,
    WoodenFences,
    WoodenTrapdoors,
    WoodenGates,
    Purpur,
    Signs,
    Torch,
    RedstoneTorch,
    SoulTorch,
    CopperTorch,
    Torches,
    Lanterns,
    Rails,
    Swords,
    Shovels,
    Pickaxes,
    Axes,
    Hoes,
    Helmets,
    HeadEquippable,
    Chestplates,
    ChestEquippable,
    Leggings,
    Boots,
    Armor,
    Bows,
    ThrowableProjectiles,
    Colorable,
    Coral,
    CoralFans,
    CoralBlocks,
    Enchantable,
    RawOres,
    CommandBlocks,
    DeepslateOres,
    RawOreBlocks,
    OxidizedCopperBlocks,
    WeatheredCopperBlocks,
    ExposedCopperBlocks,
    UnaffectedCopperBlocks,
    WaxedCopperBlocks,
    UnwaxedCopperBlocks,
    CopperBlocks,
    FullCopperBlocks,
    CutCopperBlocks,
    CutCopperStairs,
    CutCopperSlabs,
    WoodenTools,
    StoneTools,
    CopperTools,
    IronTools,
    GoldenTools,
    DiamondTools,
    NetheriteTools,
}

impl MaterialTags {
    pub const ALL: &[Self] = &[
        Self::Arrows,
        Self::Beds,
        Self::Buckets,
        Self::Coals,
        Self::CobblestoneWalls,
        Self::Cobblestones,
        Self::Concretes,
        Self::ConcretePowder,
        Self::CookedFish,
        Self::Doors,
        Self::Dyes,
        Self::FenceGates,
        Self::Fences,
        Self::FishBuckets,
        Self::Glass,
        Self::GlassPanes,
        Self::GlazedTerracotta,
        Self::StainedTerracotta,
        Self::Terracotta,
        Self::GoldenApples,
        Self::HorseArmors,
        Self::InfestedBlocks,
        Self::MushroomBlocks,
        Self::Mushrooms,
        Self::MusicDiscs,
        Self::Ores,
        Self::Pistons,
        Self::Potatoes,
        Self::PressurePlates,
        Self::Prismarine,
        Self::PrismarineSlabs,
        Self::PrismarineStairs,
        Self::Pumpkins,
        Self::QuartzBlocks,
        Self::RawFish,
        Self::RedSandstones,
        Self::Sandstones,
        Self::Sponges,
        Self::ShulkerBoxes,
        Self::Skulls,
        Self::SpawnEggs,
        Self::StainedGlass,
        Self::StainedGlassPanes,
        Self::Trapdoors,
        Self::WoodenDoors,
        Self::WoodenFences,
        Self::WoodenTrapdoors,
        Self::WoodenGates,
        Self::Purpur,
        Self::Signs,
        Self::Torch,
        Self::RedstoneTorch,
        Self::SoulTorch,
        Self::CopperTorch,
        Self::Torches,
        Self::Lanterns,
        Self::Rails,
        Self::Swords,
        Self::Shovels,
        Self::Pickaxes,
        Self::Axes,
        Self::Hoes,
        Self::Helmets,
        Self::HeadEquippable,
        Self::Chestplates,
        Self::ChestEquippable,
        Self::Leggings,
        Self::Boots,
        Self::Armor,
        Self::Bows,
        Self::ThrowableProjectiles,
        Self::Colorable,
        Self::Coral,
        Self::CoralFans,
        Self::CoralBlocks,
        Self::Enchantable,
        Self::RawOres,
        Self::CommandBlocks,
        Self::DeepslateOres,
        Self::RawOreBlocks,
        Self::OxidizedCopperBlocks,
        Self::WeatheredCopperBlocks,
        Self::ExposedCopperBlocks,
        Self::UnaffectedCopperBlocks,
        Self::WaxedCopperBlocks,
        Self::UnwaxedCopperBlocks,
        Self::CopperBlocks,
        Self::FullCopperBlocks,
        Self::CutCopperBlocks,
        Self::CutCopperStairs,
        Self::CutCopperSlabs,
        Self::WoodenTools,
        Self::StoneTools,
        Self::CopperTools,
        Self::IronTools,
        Self::GoldenTools,
        Self::DiamondTools,
        Self::NetheriteTools,
    ];

    pub const ARROWS: Self = Self::Arrows;
    pub const BEDS: Self = Self::Beds;
    pub const BUCKETS: Self = Self::Buckets;
    pub const COALS: Self = Self::Coals;
    pub const COBBLESTONE_WALLS: Self = Self::CobblestoneWalls;
    pub const COBBLESTONES: Self = Self::Cobblestones;
    pub const CONCRETES: Self = Self::Concretes;
    pub const CONCRETE_POWDER: Self = Self::ConcretePowder;
    pub const COOKED_FISH: Self = Self::CookedFish;
    pub const DOORS: Self = Self::Doors;
    pub const DYES: Self = Self::Dyes;
    pub const FENCE_GATES: Self = Self::FenceGates;
    pub const FENCES: Self = Self::Fences;
    pub const FISH_BUCKETS: Self = Self::FishBuckets;
    pub const GLASS: Self = Self::Glass;
    pub const GLASS_PANES: Self = Self::GlassPanes;
    pub const GLAZED_TERRACOTTA: Self = Self::GlazedTerracotta;
    pub const STAINED_TERRACOTTA: Self = Self::StainedTerracotta;
    pub const TERRACOTTA: Self = Self::Terracotta;
    pub const GOLDEN_APPLES: Self = Self::GoldenApples;
    pub const HORSE_ARMORS: Self = Self::HorseArmors;
    pub const INFESTED_BLOCKS: Self = Self::InfestedBlocks;
    pub const MUSHROOM_BLOCKS: Self = Self::MushroomBlocks;
    pub const MUSHROOMS: Self = Self::Mushrooms;
    pub const MUSIC_DISCS: Self = Self::MusicDiscs;
    pub const ORES: Self = Self::Ores;
    pub const PISTONS: Self = Self::Pistons;
    pub const POTATOES: Self = Self::Potatoes;
    pub const PRESSURE_PLATES: Self = Self::PressurePlates;
    pub const PRISMARINE: Self = Self::Prismarine;
    pub const PRISMARINE_SLABS: Self = Self::PrismarineSlabs;
    pub const PRISMARINE_STAIRS: Self = Self::PrismarineStairs;
    pub const PUMPKINS: Self = Self::Pumpkins;
    pub const QUARTZ_BLOCKS: Self = Self::QuartzBlocks;
    pub const RAW_FISH: Self = Self::RawFish;
    pub const RED_SANDSTONES: Self = Self::RedSandstones;
    pub const SANDSTONES: Self = Self::Sandstones;
    pub const SPONGES: Self = Self::Sponges;
    pub const SHULKER_BOXES: Self = Self::ShulkerBoxes;
    pub const SKULLS: Self = Self::Skulls;
    pub const SPAWN_EGGS: Self = Self::SpawnEggs;
    pub const STAINED_GLASS: Self = Self::StainedGlass;
    pub const STAINED_GLASS_PANES: Self = Self::StainedGlassPanes;
    pub const TRAPDOORS: Self = Self::Trapdoors;
    pub const WOODEN_DOORS: Self = Self::WoodenDoors;
    pub const WOODEN_FENCES: Self = Self::WoodenFences;
    pub const WOODEN_TRAPDOORS: Self = Self::WoodenTrapdoors;
    pub const WOODEN_GATES: Self = Self::WoodenGates;
    pub const PURPUR: Self = Self::Purpur;
    pub const SIGNS: Self = Self::Signs;
    pub const TORCH: Self = Self::Torch;
    pub const REDSTONE_TORCH: Self = Self::RedstoneTorch;
    pub const SOUL_TORCH: Self = Self::SoulTorch;
    pub const COPPER_TORCH: Self = Self::CopperTorch;
    pub const TORCHES: Self = Self::Torches;
    pub const LANTERNS: Self = Self::Lanterns;
    pub const RAILS: Self = Self::Rails;
    pub const SWORDS: Self = Self::Swords;
    pub const SHOVELS: Self = Self::Shovels;
    pub const PICKAXES: Self = Self::Pickaxes;
    pub const AXES: Self = Self::Axes;
    pub const HOES: Self = Self::Hoes;
    pub const HELMETS: Self = Self::Helmets;
    pub const HEAD_EQUIPPABLE: Self = Self::HeadEquippable;
    pub const CHESTPLATES: Self = Self::Chestplates;
    pub const CHEST_EQUIPPABLE: Self = Self::ChestEquippable;
    pub const LEGGINGS: Self = Self::Leggings;
    pub const BOOTS: Self = Self::Boots;
    pub const ARMOR: Self = Self::Armor;
    pub const BOWS: Self = Self::Bows;
    pub const THROWABLE_PROJECTILES: Self = Self::ThrowableProjectiles;
    pub const COLORABLE: Self = Self::Colorable;
    pub const CORAL: Self = Self::Coral;
    pub const CORAL_FANS: Self = Self::CoralFans;
    pub const CORAL_BLOCKS: Self = Self::CoralBlocks;
    pub const ENCHANTABLE: Self = Self::Enchantable;
    pub const RAW_ORES: Self = Self::RawOres;
    pub const COMMAND_BLOCKS: Self = Self::CommandBlocks;
    pub const DEEPSLATE_ORES: Self = Self::DeepslateOres;
    pub const RAW_ORE_BLOCKS: Self = Self::RawOreBlocks;
    pub const OXIDIZED_COPPER_BLOCKS: Self = Self::OxidizedCopperBlocks;
    pub const WEATHERED_COPPER_BLOCKS: Self = Self::WeatheredCopperBlocks;
    pub const EXPOSED_COPPER_BLOCKS: Self = Self::ExposedCopperBlocks;
    pub const UNAFFECTED_COPPER_BLOCKS: Self = Self::UnaffectedCopperBlocks;
    pub const WAXED_COPPER_BLOCKS: Self = Self::WaxedCopperBlocks;
    pub const UNWAXED_COPPER_BLOCKS: Self = Self::UnwaxedCopperBlocks;
    pub const COPPER_BLOCKS: Self = Self::CopperBlocks;
    pub const FULL_COPPER_BLOCKS: Self = Self::FullCopperBlocks;
    pub const CUT_COPPER_BLOCKS: Self = Self::CutCopperBlocks;
    pub const CUT_COPPER_STAIRS: Self = Self::CutCopperStairs;
    pub const CUT_COPPER_SLABS: Self = Self::CutCopperSlabs;
    pub const WOODEN_TOOLS: Self = Self::WoodenTools;
    pub const STONE_TOOLS: Self = Self::StoneTools;
    pub const COPPER_TOOLS: Self = Self::CopperTools;
    pub const IRON_TOOLS: Self = Self::IronTools;
    pub const GOLDEN_TOOLS: Self = Self::GoldenTools;
    pub const DIAMOND_TOOLS: Self = Self::DiamondTools;
    pub const NETHERITE_TOOLS: Self = Self::NetheriteTools;

    pub(super) fn recipe(self) -> (NamespacedKey, &'static [Operation]) {
        match self {
            Self::Arrows => (
                NamespacedKey::literal("paper", "arrows_settag"),
                &[Vanilla(Item, "arrows")],
            ),
            Self::Beds => (
                NamespacedKey::literal("paper", "beds_settag"),
                &[Vanilla(Block, "beds")],
            ),
            Self::Buckets => (
                NamespacedKey::literal("paper", "buckets_settag"),
                &[Match(|name| name.ends_with("BUCKET")), Size(12)],
            ),
            Self::Coals => (
                NamespacedKey::literal("paper", "coals_settag"),
                &[Vanilla(Item, "coals")],
            ),
            Self::CobblestoneWalls => (
                NamespacedKey::literal("paper", "cobblestone_walls_settag"),
                &[Match(|name| name.ends_with("COBBLESTONE_WALL")), Size(2)],
            ),
            Self::Cobblestones => (
                NamespacedKey::literal("paper", "cobblestones_settag"),
                &[Add(&["COBBLESTONE", "MOSSY_COBBLESTONE"])],
            ),
            Self::Concretes => (
                NamespacedKey::literal("paper", "concretes_settag"),
                &[Vanilla(Block, "concrete")],
            ),
            Self::ConcretePowder => (
                NamespacedKey::literal("paper", "concrete_powders_settag"),
                &[Vanilla(Block, "concrete_powders")],
            ),
            Self::CookedFish => (
                NamespacedKey::literal("paper", "cooked_fish_settag"),
                &[Add(&["COOKED_COD", "COOKED_SALMON"])],
            ),
            Self::Doors => (
                NamespacedKey::literal("paper", "doors_settag"),
                &[Vanilla(Block, "doors")],
            ),
            Self::Dyes => (
                NamespacedKey::literal("paper", "dyes_settag"),
                &[Vanilla(Item, "dyes")],
            ),
            Self::FenceGates => (
                NamespacedKey::literal("paper", "fence_gates_settag"),
                &[Vanilla(Block, "fence_gates")],
            ),
            Self::Fences => (
                NamespacedKey::literal("paper", "fences_settag"),
                &[Vanilla(Block, "fences")],
            ),
            Self::FishBuckets => (
                NamespacedKey::literal("paper", "fish_buckets_settag"),
                &[Add(&[
                    "COD_BUCKET",
                    "PUFFERFISH_BUCKET",
                    "SALMON_BUCKET",
                    "TROPICAL_FISH_BUCKET",
                ])],
            ),
            Self::Glass => (
                NamespacedKey::literal("paper", "glass_settag"),
                &[
                    Match(|name| name.ends_with("_GLASS")),
                    Add(&["GLASS"]),
                    Size(18),
                ],
            ),
            Self::GlassPanes => (
                NamespacedKey::literal("paper", "glass_panes_settag"),
                &[Match(|name| name.ends_with("GLASS_PANE")), Size(17)],
            ),
            Self::GlazedTerracotta => (
                NamespacedKey::literal("paper", "glazed_terracotta_settag"),
                &[Vanilla(Block, "glazed_terracotta")],
            ),
            Self::StainedTerracotta => (
                NamespacedKey::literal("paper", "stained_terracotta_settag"),
                &[
                    Match(|name| name.ends_with("TERRACOTTA")),
                    Remove(&["TERRACOTTA"]),
                    Exclude(|name| name.ends_with("GLAZED_TERRACOTTA")),
                    Size(16),
                ],
            ),
            Self::Terracotta => (
                NamespacedKey::literal("paper", "terracotta_settag"),
                &[Match(|name| name.ends_with("TERRACOTTA")), Size(33)],
            ),
            Self::GoldenApples => (
                NamespacedKey::literal("paper", "golden_apples_settag"),
                &[Match(|name| name.ends_with("GOLDEN_APPLE")), Size(2)],
            ),
            Self::HorseArmors => (
                NamespacedKey::literal("paper", "horse_armors_settag"),
                &[Match(|name| name.ends_with("_HORSE_ARMOR")), Size(6)],
            ),
            Self::InfestedBlocks => (
                NamespacedKey::literal("paper", "infested_blocks_settag"),
                &[Match(|name| name.starts_with("INFESTED_")), Size(7)],
            ),
            Self::MushroomBlocks => (
                NamespacedKey::literal("paper", "mushroom_blocks_settag"),
                &[
                    Match(|name| name.ends_with("MUSHROOM_BLOCK")),
                    Add(&["MUSHROOM_STEM"]),
                    Size(3),
                ],
            ),
            Self::Mushrooms => (
                NamespacedKey::literal("paper", "mushrooms_settag"),
                &[Vanilla(Item, "mushrooms")],
            ),
            Self::MusicDiscs => (
                NamespacedKey::literal("paper", "music_discs_settag"),
                &[Match(|name| name.starts_with("MUSIC_DISC_")), Size(22)],
            ),
            Self::Ores => (
                NamespacedKey::literal("paper", "ores_settag"),
                &[Vanilla(Block, "ores"), Add(&["ANCIENT_DEBRIS"])],
            ),
            Self::Pistons => (
                NamespacedKey::literal("paper", "pistons_settag"),
                &[Match(|name| name.contains("PISTON")), Size(4)],
            ),
            Self::Potatoes => (
                NamespacedKey::literal("paper", "potatoes_settag"),
                &[Match(|name| name.ends_with("POTATO")), Size(3)],
            ),
            Self::PressurePlates => (
                NamespacedKey::literal("paper", "pressure_plates_settag"),
                &[Vanilla(Block, "pressure_plates")],
            ),
            Self::Prismarine => (
                NamespacedKey::literal("paper", "prismarine_settag"),
                &[Add(&["PRISMARINE", "PRISMARINE_BRICKS", "DARK_PRISMARINE"])],
            ),
            Self::PrismarineSlabs => (
                NamespacedKey::literal("paper", "prismarine_slabs_settag"),
                &[Add(&[
                    "PRISMARINE_SLAB",
                    "PRISMARINE_BRICK_SLAB",
                    "DARK_PRISMARINE_SLAB",
                ])],
            ),
            Self::PrismarineStairs => (
                NamespacedKey::literal("paper", "prismarine_stairs_settag"),
                &[Add(&[
                    "PRISMARINE_STAIRS",
                    "PRISMARINE_BRICK_STAIRS",
                    "DARK_PRISMARINE_STAIRS",
                ])],
            ),
            Self::Pumpkins => (
                NamespacedKey::literal("paper", "pumpkins_settag"),
                &[Add(&["CARVED_PUMPKIN", "JACK_O_LANTERN", "PUMPKIN"])],
            ),
            Self::QuartzBlocks => (
                NamespacedKey::literal("paper", "quartz_blocks_settag"),
                &[Add(&[
                    "QUARTZ_BLOCK",
                    "QUARTZ_PILLAR",
                    "CHISELED_QUARTZ_BLOCK",
                    "SMOOTH_QUARTZ",
                ])],
            ),
            Self::RawFish => (
                NamespacedKey::literal("paper", "raw_fish_settag"),
                &[Add(&["COD", "PUFFERFISH", "SALMON", "TROPICAL_FISH"])],
            ),
            Self::RedSandstones => (
                NamespacedKey::literal("paper", "red_sandstones_settag"),
                &[Match(|name| name.ends_with("RED_SANDSTONE")), Size(4)],
            ),
            Self::Sandstones => (
                NamespacedKey::literal("paper", "sandstones_settag"),
                &[Add(&[
                    "SANDSTONE",
                    "CHISELED_SANDSTONE",
                    "CUT_SANDSTONE",
                    "SMOOTH_SANDSTONE",
                ])],
            ),
            Self::Sponges => (
                NamespacedKey::literal("paper", "sponges_settag"),
                &[Match(|name| name.ends_with("SPONGE")), Size(2)],
            ),
            Self::ShulkerBoxes => (
                NamespacedKey::literal("paper", "shulker_boxes_settag"),
                &[Vanilla(Block, "shulker_boxes")],
            ),
            Self::Skulls => (
                NamespacedKey::literal("paper", "skulls_settag"),
                &[
                    Match(|name| name.ends_with("_HEAD")),
                    Match(|name| name.ends_with("_SKULL")),
                    Remove(&["PISTON_HEAD"]),
                    Size(14),
                ],
            ),
            Self::SpawnEggs => (
                NamespacedKey::literal("paper", "spawn_eggs_settag"),
                &[Match(|name| name.ends_with("_SPAWN_EGG")), Size(88)],
            ),
            Self::StainedGlass => (
                NamespacedKey::literal("paper", "stained_glass_settag"),
                &[Match(|name| name.ends_with("_STAINED_GLASS")), Size(16)],
            ),
            Self::StainedGlassPanes => (
                NamespacedKey::literal("paper", "stained_glass_panes_settag"),
                &[Match(|name| name.ends_with("STAINED_GLASS_PANE")), Size(16)],
            ),
            Self::Trapdoors => (
                NamespacedKey::literal("paper", "trapdoors_settag"),
                &[Vanilla(Block, "trapdoors")],
            ),
            Self::WoodenDoors => (
                NamespacedKey::literal("paper", "wooden_doors_settag"),
                &[Vanilla(Block, "wooden_doors")],
            ),
            Self::WoodenFences => (
                NamespacedKey::literal("paper", "wooden_fences_settag"),
                &[Vanilla(Block, "wooden_fences")],
            ),
            Self::WoodenTrapdoors => (
                NamespacedKey::literal("paper", "wooden_trapdoors_settag"),
                &[Vanilla(Block, "wooden_trapdoors")],
            ),
            Self::WoodenGates => (
                NamespacedKey::literal("paper", "wooden_gates_settag"),
                &[Vanilla(Block, "fence_gates")],
            ),
            Self::Purpur => (
                NamespacedKey::literal("paper", "purpur_settag"),
                &[Match(|name| name.starts_with("PURPUR_")), Size(4)],
            ),
            Self::Signs => (
                NamespacedKey::literal("paper", "signs_settag"),
                &[Vanilla(Block, "all_signs")],
            ),
            Self::Torch => (
                NamespacedKey::literal("paper", "torch_settag"),
                &[Add(&["TORCH", "WALL_TORCH"]), Size(2)],
            ),
            Self::RedstoneTorch => (
                NamespacedKey::literal("paper", "redstone_torch_settag"),
                &[Add(&["REDSTONE_TORCH", "REDSTONE_WALL_TORCH"]), Size(2)],
            ),
            Self::SoulTorch => (
                NamespacedKey::literal("paper", "soul_torch_settag"),
                &[Add(&["SOUL_TORCH", "SOUL_WALL_TORCH"]), Size(2)],
            ),
            Self::CopperTorch => (
                NamespacedKey::literal("paper", "copper_torch_settag"),
                &[Add(&["COPPER_TORCH", "COPPER_WALL_TORCH"]), Size(2)],
            ),
            Self::Torches => (
                NamespacedKey::literal("paper", "torches_settag"),
                &[
                    Legacy(Self::Torch),
                    Legacy(Self::RedstoneTorch),
                    Legacy(Self::SoulTorch),
                    Legacy(Self::CopperTorch),
                    Size(8),
                ],
            ),
            Self::Lanterns => (
                NamespacedKey::literal("paper", "lanterns_settag"),
                &[Vanilla(Block, "lanterns")],
            ),
            Self::Rails => (
                NamespacedKey::literal("paper", "rails_settag"),
                &[Vanilla(Block, "rails")],
            ),
            Self::Swords => (
                NamespacedKey::literal("paper", "swords_settag"),
                &[Vanilla(Item, "swords")],
            ),
            Self::Shovels => (
                NamespacedKey::literal("paper", "shovels_settag"),
                &[Vanilla(Item, "shovels")],
            ),
            Self::Pickaxes => (
                NamespacedKey::literal("paper", "pickaxes_settag"),
                &[Vanilla(Item, "pickaxes")],
            ),
            Self::Axes => (
                NamespacedKey::literal("paper", "axes_settag"),
                &[Vanilla(Item, "axes")],
            ),
            Self::Hoes => (
                NamespacedKey::literal("paper", "hoes_settag"),
                &[Vanilla(Item, "hoes")],
            ),
            Self::Helmets => (
                NamespacedKey::literal("paper", "helmets_settag"),
                &[Vanilla(Item, "head_armor")],
            ),
            Self::HeadEquippable => (
                NamespacedKey::literal("paper", "head_equippable_settag"),
                &[
                    Vanilla(Item, "head_armor"),
                    Vanilla(Item, "skulls"),
                    Add(&["CARVED_PUMPKIN"]),
                ],
            ),
            Self::Chestplates => (
                NamespacedKey::literal("paper", "chestplates_settag"),
                &[Vanilla(Item, "chest_armor")],
            ),
            Self::ChestEquippable => (
                NamespacedKey::literal("paper", "chest_equippable_settag"),
                &[Vanilla(Item, "chest_armor"), Add(&["ELYTRA"])],
            ),
            Self::Leggings => (
                NamespacedKey::literal("paper", "leggings_settag"),
                &[Vanilla(Item, "leg_armor")],
            ),
            Self::Boots => (
                NamespacedKey::literal("paper", "boots_settag"),
                &[Vanilla(Item, "foot_armor")],
            ),
            Self::Armor => (
                NamespacedKey::literal("paper", "armor_settag"),
                &[
                    Vanilla(Item, "head_armor"),
                    Vanilla(Item, "chest_armor"),
                    Vanilla(Item, "leg_armor"),
                    Vanilla(Item, "foot_armor"),
                ],
            ),
            Self::Bows => (
                NamespacedKey::literal("paper", "bows_settag"),
                &[Add(&["BOW"]), Add(&["CROSSBOW"])],
            ),
            Self::ThrowableProjectiles => (
                NamespacedKey::literal("paper", "throwable_projectiles_settag"),
                &[
                    Vanilla(Item, "eggs"),
                    Add(&[
                        "SNOWBALL",
                        "SPLASH_POTION",
                        "LINGERING_POTION",
                        "TRIDENT",
                        "ENDER_PEARL",
                        "EXPERIENCE_BOTTLE",
                        "FIREWORK_ROCKET",
                        "WIND_CHARGE",
                    ]),
                ],
            ),
            Self::Colorable => (
                NamespacedKey::literal("paper", "colorable_settag"),
                &[
                    Vanilla(Block, "wool"),
                    Vanilla(Block, "wool_carpets"),
                    Vanilla(Block, "wool_slabs"),
                    Vanilla(Block, "wool_stairs"),
                    Vanilla(Block, "concrete_slabs"),
                    Vanilla(Block, "concrete_stairs"),
                    Vanilla(Block, "shulker_boxes"),
                    Vanilla(Block, "beds"),
                    Vanilla(Item, "cushions"),
                    Legacy(Self::StainedGlass),
                    Legacy(Self::StainedGlassPanes),
                ],
            ),
            Self::Coral => (
                NamespacedKey::literal("paper", "coral_settag"),
                &[Match(|name| name.ends_with("_CORAL")), Size(10)],
            ),
            Self::CoralFans => (
                NamespacedKey::literal("paper", "coral_fans_settag"),
                &[
                    Match(|name| name.ends_with("_CORAL_FAN")),
                    Match(|name| name.ends_with("_CORAL_WALL_FAN")),
                    Size(20),
                ],
            ),
            Self::CoralBlocks => (
                NamespacedKey::literal("paper", "coral_blocks_settag"),
                &[Match(|name| name.ends_with("_CORAL_BLOCK")), Size(10)],
            ),
            Self::Enchantable => (
                NamespacedKey::literal("paper", "enchantable_settag"),
                &[Vanilla(Item, "enchantable/vanishing")],
            ),
            Self::RawOres => (
                NamespacedKey::literal("paper", "raw_ores_settag"),
                &[Add(&["RAW_COPPER", "RAW_GOLD", "RAW_IRON"])],
            ),
            Self::CommandBlocks => (
                NamespacedKey::literal("paper", "command_blocks_settag"),
                &[Match(|name| name.ends_with("COMMAND_BLOCK")), Size(3)],
            ),
            Self::DeepslateOres => (
                NamespacedKey::literal("paper", "deepslate_ores_settag"),
                &[
                    Match(|name| name.starts_with("DEEPSLATE_") && name.ends_with("_ORE")),
                    Size(8),
                ],
            ),
            Self::RawOreBlocks => (
                NamespacedKey::literal("paper", "raw_ore_blocks_settag"),
                &[Add(&[
                    "RAW_COPPER_BLOCK",
                    "RAW_GOLD_BLOCK",
                    "RAW_IRON_BLOCK",
                ])],
            ),
            Self::OxidizedCopperBlocks => (
                NamespacedKey::literal("paper", "oxidized_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("OXIDIZED_")),
                    Match(|name| name.starts_with("WAXED_OXIDIZED_")),
                    Size(30),
                ],
            ),
            Self::WeatheredCopperBlocks => (
                NamespacedKey::literal("paper", "weathered_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("WEATHERED_")),
                    Match(|name| name.starts_with("WAXED_WEATHERED_")),
                    Size(30),
                ],
            ),
            Self::ExposedCopperBlocks => (
                NamespacedKey::literal("paper", "exposed_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("EXPOSED_")),
                    Match(|name| name.starts_with("WAXED_EXPOSED_")),
                    Size(30),
                ],
            ),
            Self::UnaffectedCopperBlocks => (
                NamespacedKey::literal("paper", "unaffected_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("CUT_COPPER")),
                    Match(|name| name.starts_with("WAXED_CUT_COPPER")),
                    Match(|name| name.starts_with("WAXED_COPPER_")),
                    Match(|name| name.starts_with("COPPER_")),
                    Add(&["CHISELED_COPPER", "WAXED_CHISELED_COPPER"]),
                    Remove(&["COPPER_INGOT", "COPPER_ORE", "COPPER_NUGGET"]),
                    Remove(&["COPPER_HORSE_ARMOR", "COPPER_GOLEM_SPAWN_EGG"]),
                    Remove(&[
                        "COPPER_HELMET",
                        "COPPER_CHESTPLATE",
                        "COPPER_LEGGINGS",
                        "COPPER_BOOTS",
                    ]),
                    Remove(&[
                        "COPPER_AXE",
                        "COPPER_HOE",
                        "COPPER_PICKAXE",
                        "COPPER_SHOVEL",
                        "COPPER_SWORD",
                    ]),
                    Remove(&["COPPER_NAUTILUS_ARMOR", "COPPER_SPEAR"]),
                    Size(30),
                ],
            ),
            Self::WaxedCopperBlocks => (
                NamespacedKey::literal("paper", "waxed_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("WAXED_") && name.contains("COPPER")),
                    Size(56),
                ],
            ),
            Self::UnwaxedCopperBlocks => (
                NamespacedKey::literal("paper", "unwaxed_copper_blocks_settag"),
                &[
                    Match(|name| name.starts_with("EXPOSED_")),
                    Match(|name| name.starts_with("WEATHERED_")),
                    Match(|name| name.starts_with("OXIDIZED_")),
                    Match(|name| name.starts_with("CUT_COPPER")),
                    Add(&[
                        "COPPER_BLOCK",
                        "CHISELED_COPPER",
                        "COPPER_DOOR",
                        "COPPER_TRAPDOOR",
                        "COPPER_GRATE",
                        "COPPER_BULB",
                    ]),
                    Add(&[
                        "COPPER_BARS",
                        "COPPER_TORCH",
                        "COPPER_CHEST",
                        "COPPER_CHAIN",
                        "COPPER_WALL_TORCH",
                        "COPPER_LANTERN",
                        "COPPER_GOLEM_STATUE",
                    ]),
                    Size(61),
                ],
            ),
            Self::CopperBlocks => (
                NamespacedKey::literal("paper", "copper_blocks_settag"),
                &[
                    Legacy(Self::WaxedCopperBlocks),
                    Legacy(Self::UnwaxedCopperBlocks),
                    Size(117),
                ],
            ),
            Self::FullCopperBlocks => (
                NamespacedKey::literal("paper", "full_copper_blocks_settag"),
                &[
                    Match(|name| name.ends_with("OXIDIZED_COPPER")),
                    Match(|name| name.ends_with("WEATHERED_COPPER")),
                    Match(|name| name.ends_with("EXPOSED_COPPER")),
                    Match(|name| name.ends_with("COPPER_BLOCK")),
                    Remove(&["RAW_COPPER_BLOCK"]),
                    Size(8),
                ],
            ),
            Self::CutCopperBlocks => (
                NamespacedKey::literal("paper", "cut_copper_blocks_settag"),
                &[Match(|name| name.ends_with("CUT_COPPER")), Size(8)],
            ),
            Self::CutCopperStairs => (
                NamespacedKey::literal("paper", "cut_copper_stairs_settag"),
                &[Match(|name| name.ends_with("CUT_COPPER_STAIRS")), Size(8)],
            ),
            Self::CutCopperSlabs => (
                NamespacedKey::literal("paper", "cut_copper_slabs_settag"),
                &[Match(|name| name.ends_with("CUT_COPPER_SLAB")), Size(8)],
            ),
            Self::WoodenTools => (
                NamespacedKey::literal("paper", "wooden_tools_settag"),
                &[Add(&[
                    "WOODEN_AXE",
                    "WOODEN_HOE",
                    "WOODEN_PICKAXE",
                    "WOODEN_SHOVEL",
                    "WOODEN_SWORD",
                    "WOODEN_SPEAR",
                ])],
            ),
            Self::StoneTools => (
                NamespacedKey::literal("paper", "stone_tools_settag"),
                &[Add(&[
                    "STONE_AXE",
                    "STONE_HOE",
                    "STONE_PICKAXE",
                    "STONE_SHOVEL",
                    "STONE_SWORD",
                    "STONE_SPEAR",
                ])],
            ),
            Self::CopperTools => (
                NamespacedKey::literal("paper", "copper_tools_settag"),
                &[Add(&[
                    "COPPER_AXE",
                    "COPPER_HOE",
                    "COPPER_PICKAXE",
                    "COPPER_SHOVEL",
                    "COPPER_SWORD",
                    "COPPER_SPEAR",
                ])],
            ),
            Self::IronTools => (
                NamespacedKey::literal("paper", "iron_tools_settag"),
                &[Add(&[
                    "IRON_AXE",
                    "IRON_HOE",
                    "IRON_PICKAXE",
                    "IRON_SHOVEL",
                    "IRON_SWORD",
                    "IRON_SPEAR",
                ])],
            ),
            Self::GoldenTools => (
                NamespacedKey::literal("paper", "golden_tools_settag"),
                &[Add(&[
                    "GOLDEN_AXE",
                    "GOLDEN_HOE",
                    "GOLDEN_PICKAXE",
                    "GOLDEN_SHOVEL",
                    "GOLDEN_SWORD",
                    "GOLDEN_SPEAR",
                ])],
            ),
            Self::DiamondTools => (
                NamespacedKey::literal("paper", "diamond_tools_settag"),
                &[Add(&[
                    "DIAMOND_AXE",
                    "DIAMOND_HOE",
                    "DIAMOND_PICKAXE",
                    "DIAMOND_SHOVEL",
                    "DIAMOND_SWORD",
                    "DIAMOND_SPEAR",
                ])],
            ),
            Self::NetheriteTools => (
                NamespacedKey::literal("paper", "netherite_tools_settag"),
                &[Add(&[
                    "NETHERITE_AXE",
                    "NETHERITE_HOE",
                    "NETHERITE_PICKAXE",
                    "NETHERITE_SHOVEL",
                    "NETHERITE_SWORD",
                    "NETHERITE_SPEAR",
                ])],
            ),
        }
    }
}
