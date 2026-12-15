//! Material registration and property schemas from the generated wrappers.

use std::{collections::BTreeMap, sync::LazyLock};

use super::{
    ClassDescriptor, Interface, ProjectionClass, PropertyDescriptor, PropertyKind, PropertyValue,
    TypedBlockData, interfaces, sealed,
};

macro_rules! property {
    ($key:literal, bool($default:literal)) => {
        PropertyDescriptor { key: $key, kind: PropertyKind::Boolean, default: PropertyValue::Boolean($default) }
    };
    ($key:literal, int($default:literal, $min:literal, $max:literal)) => {
        PropertyDescriptor { key: $key, kind: PropertyKind::Integer { min: $min, max: $max }, default: PropertyValue::Integer($default) }
    };
    ($key:literal, choice($default:literal; $($value:literal),+)) => {
        PropertyDescriptor { key: $key, kind: PropertyKind::Enum(&[$($value),+]), default: PropertyValue::Enum($default) }
    };
}

macro_rules! catalog {
    ($(
        $class:ident : $nms:literal {
            interfaces [$($direct:ident),*];
            traits [$($implemented:ident),*];
            properties { $($key:literal => $kind:ident ($($value:tt)*)),* $(,)? }
            materials [$($material:literal),* $(,)?];
        }
    )*) => {
        /// Marker types for the corresponding generated Java classes.
        pub mod classes {
            $(
                #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
                pub enum $class {}
            )*
        }

        /// All projected classes, sorted by Java class name.
        pub static CLASSES: &[ClassDescriptor] = &[
            $(ClassDescriptor {
                name: stringify!($class),
                nms_class: $nms,
                interfaces: &[$(Interface::$direct),*],
                properties: &[$(property!($key, $kind($($value)*))),*],
                materials: &[$(concat!("minecraft:", $material)),*],
            }),*
        ];

        $(
            impl sealed::Class for classes::$class {}
            impl ProjectionClass for classes::$class {
                const NAME: &'static str = stringify!($class);
            }
            $(impl interfaces::$implemented for TypedBlockData<classes::$class> {})*
        )*
    };
}

catalog! {
    CraftAmethystCluster: "net.minecraft.world.level.block.AmethystClusterBlock" {
        interfaces [AmethystCluster];
        traits [AmethystCluster, Directional, Waterlogged];
        properties {
            "facing" => choice("up"; "north", "east", "south", "west", "up", "down"),
            "waterlogged" => bool(false),
        }
        materials ["amethyst_cluster", "large_amethyst_bud", "medium_amethyst_bud", "small_amethyst_bud"];
    }
    CraftAnvil: "net.minecraft.world.level.block.AnvilBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["anvil", "chipped_anvil", "damaged_anvil"];
    }
    CraftAttachedStem: "net.minecraft.world.level.block.AttachedStemBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["attached_melon_stem", "attached_pumpkin_stem"];
    }
    CraftBambooStalk: "net.minecraft.world.level.block.BambooStalkBlock" {
        interfaces [Bamboo];
        traits [Ageable, Bamboo, Sapling];
        properties {
            "age" => int(0, 0, 1),
            "leaves" => choice("none"; "none", "small", "large"),
            "stage" => int(0, 0, 1),
        }
        materials ["bamboo"];
    }
    CraftBanner: "net.minecraft.world.level.block.BannerBlock" {
        interfaces [Rotatable];
        traits [Rotatable];
        properties {
            "rotation" => int(8, 0, 15),
        }
        materials [
            "black_banner", "blue_banner", "brown_banner", "cyan_banner", "gray_banner", "green_banner",
            "light_blue_banner", "light_gray_banner", "lime_banner", "magenta_banner", "orange_banner",
            "pink_banner", "purple_banner", "red_banner", "white_banner", "yellow_banner",
        ];
    }
    CraftBarrel: "net.minecraft.world.level.block.BarrelBlock" {
        interfaces [Barrel];
        traits [Barrel, Directional, Openable];
        properties {
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
            "open" => bool(false),
        }
        materials ["barrel"];
    }
    CraftBarrier: "net.minecraft.world.level.block.BarrierBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials ["barrier"];
    }
    CraftBaseCoralFan: "net.minecraft.world.level.block.BaseCoralFanBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(true),
        }
        materials [
            "dead_brain_coral_fan", "dead_bubble_coral_fan", "dead_fire_coral_fan", "dead_horn_coral_fan",
            "dead_tube_coral_fan",
        ];
    }
    CraftBaseCoralPlant: "net.minecraft.world.level.block.BaseCoralPlantBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(true),
        }
        materials [
            "dead_brain_coral", "dead_bubble_coral", "dead_fire_coral", "dead_horn_coral", "dead_tube_coral",
        ];
    }
    CraftBaseCoralWallFan: "net.minecraft.world.level.block.BaseCoralWallFanBlock" {
        interfaces [CoralWallFan];
        traits [CoralWallFan, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(true),
        }
        materials [
            "dead_brain_coral_wall_fan", "dead_bubble_coral_wall_fan", "dead_fire_coral_wall_fan",
            "dead_horn_coral_wall_fan", "dead_tube_coral_wall_fan",
        ];
    }
    CraftBed: "net.minecraft.world.level.block.BedBlock" {
        interfaces [Bed];
        traits [Bed, Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "occupied" => bool(false),
            "part" => choice("foot"; "head", "foot"),
        }
        materials [
            "black_bed", "blue_bed", "brown_bed", "cyan_bed", "gray_bed", "green_bed", "light_blue_bed",
            "light_gray_bed", "lime_bed", "magenta_bed", "orange_bed", "pink_bed", "purple_bed", "red_bed",
            "white_bed", "yellow_bed",
        ];
    }
    CraftBeehive: "net.minecraft.world.level.block.BeehiveBlock" {
        interfaces [Beehive];
        traits [Beehive, Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "honey_level" => int(0, 0, 5),
        }
        materials ["bee_nest", "beehive"];
    }
    CraftBeetroot: "net.minecraft.world.level.block.BeetrootBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 3),
        }
        materials ["beetroots"];
    }
    CraftBell: "net.minecraft.world.level.block.BellBlock" {
        interfaces [Bell];
        traits [Bell, Directional, Powerable];
        properties {
            "attachment" => choice("floor"; "floor", "ceiling", "single_wall", "double_wall"),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["bell"];
    }
    CraftBigDripleaf: "net.minecraft.world.level.block.BigDripleafBlock" {
        interfaces [BigDripleaf];
        traits [BigDripleaf, Directional, Dripleaf, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "tilt" => choice("none"; "none", "unstable", "partial", "full"),
            "waterlogged" => bool(false),
        }
        materials ["big_dripleaf"];
    }
    CraftBigDripleafStem: "net.minecraft.world.level.block.BigDripleafStemBlock" {
        interfaces [Dripleaf];
        traits [Directional, Dripleaf, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials ["big_dripleaf_stem"];
    }
    CraftBlastFurnace: "net.minecraft.world.level.block.BlastFurnaceBlock" {
        interfaces [Furnace];
        traits [Directional, Furnace, Lightable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "lit" => bool(false),
        }
        materials ["blast_furnace"];
    }
    CraftBrewingStand: "net.minecraft.world.level.block.BrewingStandBlock" {
        interfaces [BrewingStand];
        traits [BrewingStand];
        properties {
            "has_bottle_0" => bool(false),
            "has_bottle_1" => bool(false),
            "has_bottle_2" => bool(false),
        }
        materials ["brewing_stand"];
    }
    CraftBrushable: "net.minecraft.world.level.block.BrushableBlock" {
        interfaces [Brushable];
        traits [Brushable];
        properties {
            "dusted" => int(0, 0, 3),
        }
        materials ["suspicious_gravel", "suspicious_sand"];
    }
    CraftBubbleColumn: "net.minecraft.world.level.block.BubbleColumnBlock" {
        interfaces [BubbleColumn];
        traits [BubbleColumn];
        properties {
            "drag" => bool(true),
        }
        materials ["bubble_column"];
    }
    CraftButton: "net.minecraft.world.level.block.ButtonBlock" {
        interfaces [Switch];
        traits [AttachableDirectional, Directional, FaceAttachable, Powerable, Switch];
        properties {
            "face" => choice("wall"; "floor", "wall", "ceiling"),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials [
            "acacia_button", "bamboo_button", "birch_button", "cherry_button", "crimson_button",
            "dark_oak_button", "jungle_button", "mangrove_button", "oak_button", "pale_oak_button",
            "polished_blackstone_button", "poplar_button", "spruce_button", "stone_button", "warped_button",
        ];
    }
    CraftCactus: "net.minecraft.world.level.block.CactusBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 15),
        }
        materials ["cactus"];
    }
    CraftCake: "net.minecraft.world.level.block.CakeBlock" {
        interfaces [Cake];
        traits [Cake];
        properties {
            "bites" => int(0, 0, 6),
        }
        materials ["cake"];
    }
    CraftCalibratedSculkSensor: "net.minecraft.world.level.block.CalibratedSculkSensorBlock" {
        interfaces [CalibratedSculkSensor];
        traits [AnaloguePowerable, CalibratedSculkSensor, Directional, SculkSensor, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "power" => int(0, 0, 15),
            "sculk_sensor_phase" => choice("inactive"; "inactive", "active", "cooldown"),
            "waterlogged" => bool(false),
        }
        materials ["calibrated_sculk_sensor"];
    }
    CraftCampfire: "net.minecraft.world.level.block.CampfireBlock" {
        interfaces [Campfire];
        traits [Campfire, Directional, Lightable, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "lit" => bool(true),
            "signal_fire" => bool(false),
            "waterlogged" => bool(false),
        }
        materials ["campfire", "soul_campfire"];
    }
    CraftCandle: "net.minecraft.world.level.block.CandleBlock" {
        interfaces [Candle];
        traits [Candle, Lightable, Waterlogged];
        properties {
            "candles" => int(1, 1, 4),
            "lit" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "black_candle", "blue_candle", "brown_candle", "candle", "cyan_candle", "gray_candle",
            "green_candle", "light_blue_candle", "light_gray_candle", "lime_candle", "magenta_candle",
            "orange_candle", "pink_candle", "purple_candle", "red_candle", "white_candle", "yellow_candle",
        ];
    }
    CraftCandleCake: "net.minecraft.world.level.block.CandleCakeBlock" {
        interfaces [Lightable];
        traits [Lightable];
        properties {
            "lit" => bool(false),
        }
        materials [
            "black_candle_cake", "blue_candle_cake", "brown_candle_cake", "candle_cake", "cyan_candle_cake",
            "gray_candle_cake", "green_candle_cake", "light_blue_candle_cake", "light_gray_candle_cake",
            "lime_candle_cake", "magenta_candle_cake", "orange_candle_cake", "pink_candle_cake",
            "purple_candle_cake", "red_candle_cake", "white_candle_cake", "yellow_candle_cake",
        ];
    }
    CraftCarrot: "net.minecraft.world.level.block.CarrotBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 7),
        }
        materials ["carrots"];
    }
    CraftCarvedPumpkin: "net.minecraft.world.level.block.CarvedPumpkinBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["carved_pumpkin", "jack_o_lantern"];
    }
    CraftCaveVines: "net.minecraft.world.level.block.CaveVinesBlock" {
        interfaces [CaveVines];
        traits [Ageable, CaveVines, CaveVinesPlant];
        properties {
            "age" => int(0, 0, 25),
            "berries" => bool(false),
        }
        materials ["cave_vines"];
    }
    CraftCaveVinesPlant: "net.minecraft.world.level.block.CaveVinesPlantBlock" {
        interfaces [CaveVinesPlant];
        traits [CaveVinesPlant];
        properties {
            "berries" => bool(false),
        }
        materials ["cave_vines_plant"];
    }
    CraftCeilingHangingSign: "net.minecraft.world.level.block.CeilingHangingSignBlock" {
        interfaces [HangingSign];
        traits [Attachable, HangingSign, Rotatable, Waterlogged];
        properties {
            "attached" => bool(false),
            "rotation" => int(8, 0, 15),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_hanging_sign", "bamboo_hanging_sign", "birch_hanging_sign", "cherry_hanging_sign",
            "crimson_hanging_sign", "dark_oak_hanging_sign", "jungle_hanging_sign", "mangrove_hanging_sign",
            "oak_hanging_sign", "pale_oak_hanging_sign", "poplar_hanging_sign", "spruce_hanging_sign",
            "warped_hanging_sign",
        ];
    }
    CraftChain: "net.minecraft.world.level.block.ChainBlock" {
        interfaces [Chain];
        traits [Chain, Orientable, Waterlogged];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
            "waterlogged" => bool(false),
        }
        materials [
            "iron_chain", "waxed_copper_chain", "waxed_exposed_copper_chain", "waxed_oxidized_copper_chain",
            "waxed_weathered_copper_chain",
        ];
    }
    CraftChest: "net.minecraft.world.level.block.ChestBlock" {
        interfaces [Chest];
        traits [Chest, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "type" => choice("single"; "single", "left", "right"),
            "waterlogged" => bool(false),
        }
        materials ["chest"];
    }
    CraftChiseledBookShelf: "net.minecraft.world.level.block.ChiseledBookShelfBlock" {
        interfaces [ChiseledBookshelf];
        traits [ChiseledBookshelf, Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "slot_0_occupied" => bool(false),
            "slot_1_occupied" => bool(false),
            "slot_2_occupied" => bool(false),
            "slot_3_occupied" => bool(false),
            "slot_4_occupied" => bool(false),
            "slot_5_occupied" => bool(false),
        }
        materials ["chiseled_bookshelf"];
    }
    CraftChorusFlower: "net.minecraft.world.level.block.ChorusFlowerBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 5),
        }
        materials ["chorus_flower"];
    }
    CraftChorusPlant: "net.minecraft.world.level.block.ChorusPlantBlock" {
        interfaces [MultipleFacing];
        traits [MultipleFacing];
        properties {
            "down" => bool(false),
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "west" => bool(false),
        }
        materials ["chorus_plant"];
    }
    CraftCocoa: "net.minecraft.world.level.block.CocoaBlock" {
        interfaces [Cocoa];
        traits [Ageable, Cocoa, Directional];
        properties {
            "age" => int(0, 0, 2),
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["cocoa"];
    }
    CraftCommandBlock: "net.minecraft.world.level.block.CommandBlock" {
        interfaces [CommandBlock];
        traits [CommandBlock, Directional];
        properties {
            "conditional" => bool(false),
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
        }
        materials ["chain_command_block", "command_block", "repeating_command_block"];
    }
    CraftComparator: "net.minecraft.world.level.block.ComparatorBlock" {
        interfaces [Comparator];
        traits [Comparator, Directional, Powerable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "mode" => choice("compare"; "compare", "subtract"),
            "powered" => bool(false),
        }
        materials ["comparator"];
    }
    CraftComposter: "net.minecraft.world.level.block.ComposterBlock" {
        interfaces [Levelled];
        traits [Levelled];
        properties {
            "level" => int(0, 0, 8),
        }
        materials ["composter"];
    }
    CraftConduit: "net.minecraft.world.level.block.ConduitBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(true),
        }
        materials ["conduit"];
    }
    CraftCopperBulb: "net.minecraft.world.level.block.CopperBulbBlock" {
        interfaces [CopperBulb];
        traits [CopperBulb, Lightable, Powerable];
        properties {
            "lit" => bool(false),
            "powered" => bool(false),
        }
        materials [
            "waxed_copper_bulb", "waxed_exposed_copper_bulb", "waxed_oxidized_copper_bulb",
            "waxed_weathered_copper_bulb",
        ];
    }
    CraftCopperChest: "net.minecraft.world.level.block.CopperChestBlock" {
        interfaces [Chest];
        traits [Chest, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "type" => choice("single"; "single", "left", "right"),
            "waterlogged" => bool(false),
        }
        materials [
            "waxed_copper_chest", "waxed_exposed_copper_chest", "waxed_oxidized_copper_chest",
            "waxed_weathered_copper_chest",
        ];
    }
    CraftCopperGolemStatue: "net.minecraft.world.level.block.CopperGolemStatueBlock" {
        interfaces [CopperGolemStatue];
        traits [CopperGolemStatue, Directional, Waterlogged];
        properties {
            "copper_golem_pose" => choice("standing"; "standing", "sitting", "running", "star"),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials [
            "waxed_copper_golem_statue", "waxed_exposed_copper_golem_statue",
            "waxed_oxidized_copper_golem_statue", "waxed_weathered_copper_golem_statue",
        ];
    }
    CraftCoralFan: "net.minecraft.world.level.block.CoralFanBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(true),
        }
        materials [
            "brain_coral_fan", "bubble_coral_fan", "fire_coral_fan", "horn_coral_fan", "tube_coral_fan",
        ];
    }
    CraftCoralPlant: "net.minecraft.world.level.block.CoralPlantBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(true),
        }
        materials ["brain_coral", "bubble_coral", "fire_coral", "horn_coral", "tube_coral"];
    }
    CraftCoralWallFan: "net.minecraft.world.level.block.CoralWallFanBlock" {
        interfaces [CoralWallFan];
        traits [CoralWallFan, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(true),
        }
        materials [
            "brain_coral_wall_fan", "bubble_coral_wall_fan", "fire_coral_wall_fan", "horn_coral_wall_fan",
            "tube_coral_wall_fan",
        ];
    }
    CraftCrafter: "net.minecraft.world.level.block.CrafterBlock" {
        interfaces [Crafter];
        traits [Crafter];
        properties {
            "crafting" => bool(false),
            "orientation" => choice("north_up"; "down_east", "down_north", "down_south", "down_west", "up_east", "up_north", "up_south", "up_west", "west_up", "east_up", "north_up", "south_up"),
            "triggered" => bool(false),
        }
        materials ["crafter"];
    }
    CraftCreakingHeart: "net.minecraft.world.level.block.CreakingHeartBlock" {
        interfaces [CreakingHeart];
        traits [CreakingHeart, Orientable];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
            "creaking_heart_state" => choice("uprooted"; "uprooted", "dormant", "awake"),
            "natural" => bool(false),
        }
        materials ["creaking_heart"];
    }
    CraftCrop: "net.minecraft.world.level.block.CropBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 7),
        }
        materials ["wheat"];
    }
    CraftDaylightDetector: "net.minecraft.world.level.block.DaylightDetectorBlock" {
        interfaces [DaylightDetector];
        traits [AnaloguePowerable, DaylightDetector];
        properties {
            "inverted" => bool(false),
            "power" => int(0, 0, 15),
        }
        materials ["daylight_detector"];
    }
    CraftDecoratedPot: "net.minecraft.world.level.block.DecoratedPotBlock" {
        interfaces [DecoratedPot];
        traits [DecoratedPot, Directional, Waterlogged];
        properties {
            "cracked" => bool(false),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials ["decorated_pot"];
    }
    CraftDetectorRail: "net.minecraft.world.level.block.DetectorRailBlock" {
        interfaces [RedstoneRail];
        traits [Powerable, Rail, RedstoneRail, Waterlogged];
        properties {
            "powered" => bool(false),
            "shape" => choice("north_south"; "north_south", "east_west", "ascending_east", "ascending_west", "ascending_north", "ascending_south"),
            "waterlogged" => bool(false),
        }
        materials ["detector_rail"];
    }
    CraftDispenser: "net.minecraft.world.level.block.DispenserBlock" {
        interfaces [Dispenser];
        traits [Directional, Dispenser];
        properties {
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
            "triggered" => bool(false),
        }
        materials ["dispenser"];
    }
    CraftDoor: "net.minecraft.world.level.block.DoorBlock" {
        interfaces [Door];
        traits [Bisected, Directional, Door, Openable, Powerable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("lower"; "upper", "lower"),
            "hinge" => choice("left"; "left", "right"),
            "open" => bool(false),
            "powered" => bool(false),
        }
        materials [
            "acacia_door", "bamboo_door", "birch_door", "cherry_door", "crimson_door", "dark_oak_door",
            "iron_door", "jungle_door", "mangrove_door", "oak_door", "pale_oak_door", "poplar_door",
            "spruce_door", "warped_door", "waxed_copper_door", "waxed_exposed_copper_door",
            "waxed_oxidized_copper_door", "waxed_weathered_copper_door",
        ];
    }
    CraftDoublePlant: "net.minecraft.world.level.block.DoublePlantBlock" {
        interfaces [Bisected];
        traits [Bisected];
        properties {
            "half" => choice("lower"; "upper", "lower"),
        }
        materials ["large_fern", "pitcher_plant", "tall_grass"];
    }
    CraftDriedGhast: "net.minecraft.world.level.block.DriedGhastBlock" {
        interfaces [DriedGhast];
        traits [Directional, DriedGhast, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "hydration" => int(0, 0, 3),
            "waterlogged" => bool(false),
        }
        materials ["dried_ghast"];
    }
    CraftDropper: "net.minecraft.world.level.block.DropperBlock" {
        interfaces [Dispenser];
        traits [Directional, Dispenser];
        properties {
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
            "triggered" => bool(false),
        }
        materials ["dropper"];
    }
    CraftEndPortalFrame: "net.minecraft.world.level.block.EndPortalFrameBlock" {
        interfaces [EndPortalFrame];
        traits [Directional, EndPortalFrame];
        properties {
            "eye" => bool(false),
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["end_portal_frame"];
    }
    CraftEndRod: "net.minecraft.world.level.block.EndRodBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("up"; "north", "east", "south", "west", "up", "down"),
        }
        materials ["end_rod"];
    }
    CraftEnderChest: "net.minecraft.world.level.block.EnderChestBlock" {
        interfaces [EnderChest];
        traits [Directional, EnderChest, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials ["ender_chest"];
    }
    CraftFarmland: "net.minecraft.world.level.block.FarmlandBlock" {
        interfaces [Farmland];
        traits [Farmland];
        properties {
            "moisture" => int(0, 0, 7),
        }
        materials ["farmland"];
    }
    CraftFence: "net.minecraft.world.level.block.FenceBlock" {
        interfaces [Fence];
        traits [Fence, MultipleFacing, Waterlogged];
        properties {
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials [
            "acacia_fence", "bamboo_fence", "birch_fence", "cherry_fence", "crimson_fence", "dark_oak_fence",
            "jungle_fence", "mangrove_fence", "nether_brick_fence", "oak_fence", "pale_oak_fence",
            "poplar_fence", "spruce_fence", "warped_fence",
        ];
    }
    CraftFenceGate: "net.minecraft.world.level.block.FenceGateBlock" {
        interfaces [Gate];
        traits [Directional, Gate, Openable, Powerable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "in_wall" => bool(false),
            "open" => bool(false),
            "powered" => bool(false),
        }
        materials [
            "acacia_fence_gate", "bamboo_fence_gate", "birch_fence_gate", "cherry_fence_gate",
            "crimson_fence_gate", "dark_oak_fence_gate", "jungle_fence_gate", "mangrove_fence_gate",
            "oak_fence_gate", "pale_oak_fence_gate", "poplar_fence_gate", "spruce_fence_gate",
            "warped_fence_gate",
        ];
    }
    CraftFire: "net.minecraft.world.level.block.FireBlock" {
        interfaces [Fire];
        traits [Ageable, Fire, MultipleFacing];
        properties {
            "age" => int(0, 0, 15),
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "west" => bool(false),
        }
        materials ["fire"];
    }
    CraftFlowerBed: "net.minecraft.world.level.block.FlowerBedBlock" {
        interfaces [FlowerBed];
        traits [Directional, FlowerBed];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "flower_amount" => int(1, 1, 4),
        }
        materials ["pink_petals", "wildflowers"];
    }
    CraftFrostedIce: "net.minecraft.world.level.block.FrostedIceBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 3),
        }
        materials ["frosted_ice"];
    }
    CraftFurnace: "net.minecraft.world.level.block.FurnaceBlock" {
        interfaces [Furnace];
        traits [Directional, Furnace, Lightable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "lit" => bool(false),
        }
        materials ["furnace"];
    }
    CraftGlazedTerracotta: "net.minecraft.world.level.block.GlazedTerracottaBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials [
            "black_glazed_terracotta", "blue_glazed_terracotta", "brown_glazed_terracotta",
            "cyan_glazed_terracotta", "gray_glazed_terracotta", "green_glazed_terracotta",
            "light_blue_glazed_terracotta", "light_gray_glazed_terracotta", "lime_glazed_terracotta",
            "magenta_glazed_terracotta", "orange_glazed_terracotta", "pink_glazed_terracotta",
            "purple_glazed_terracotta", "red_glazed_terracotta", "white_glazed_terracotta",
            "yellow_glazed_terracotta",
        ];
    }
    CraftGlowLichen: "net.minecraft.world.level.block.GlowLichenBlock" {
        interfaces [GlowLichen];
        traits [GlowLichen, MultipleFacing, Waterlogged];
        properties {
            "down" => bool(false),
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials ["glow_lichen"];
    }
    CraftGrass: "net.minecraft.world.level.block.GrassBlock" {
        interfaces [Snowable];
        traits [Snowable];
        properties {
            "snowy" => bool(false),
        }
        materials ["grass_block"];
    }
    CraftGrindstone: "net.minecraft.world.level.block.GrindstoneBlock" {
        interfaces [Grindstone];
        traits [AttachableDirectional, Directional, FaceAttachable, Grindstone];
        properties {
            "face" => choice("wall"; "floor", "wall", "ceiling"),
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["grindstone"];
    }
    CraftHangingMoss: "net.minecraft.world.level.block.HangingMossBlock" {
        interfaces [HangingMoss];
        traits [HangingMoss];
        properties {
            "tip" => bool(true),
        }
        materials ["pale_hanging_moss"];
    }
    CraftHangingRoots: "net.minecraft.world.level.block.HangingRootsBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials ["hanging_roots"];
    }
    CraftHay: "net.minecraft.world.level.block.HayBlock" {
        interfaces [Orientable];
        traits [Orientable];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
        }
        materials ["hay_block"];
    }
    CraftHeavyCore: "net.minecraft.world.level.block.HeavyCoreBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials ["heavy_core"];
    }
    CraftHopper: "net.minecraft.world.level.block.HopperBlock" {
        interfaces [Hopper];
        traits [Directional, Hopper];
        properties {
            "enabled" => bool(true),
            "facing" => choice("down"; "down", "north", "south", "west", "east"),
        }
        materials ["hopper"];
    }
    CraftHugeMushroom: "net.minecraft.world.level.block.HugeMushroomBlock" {
        interfaces [MultipleFacing];
        traits [MultipleFacing];
        properties {
            "down" => bool(true),
            "east" => bool(true),
            "north" => bool(true),
            "south" => bool(true),
            "up" => bool(true),
            "west" => bool(true),
        }
        materials ["brown_mushroom_block", "mushroom_stem", "red_mushroom_block"];
    }
    CraftInfestedRotatedPillar: "net.minecraft.world.level.block.InfestedRotatedPillarBlock" {
        interfaces [Orientable];
        traits [Orientable];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
        }
        materials ["infested_deepslate"];
    }
    CraftIronBars: "net.minecraft.world.level.block.IronBarsBlock" {
        interfaces [Fence];
        traits [Fence, MultipleFacing, Waterlogged];
        properties {
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials [
            "glass_pane", "iron_bars", "waxed_copper_bars", "waxed_exposed_copper_bars",
            "waxed_oxidized_copper_bars", "waxed_weathered_copper_bars",
        ];
    }
    CraftJigsaw: "net.minecraft.world.level.block.JigsawBlock" {
        interfaces [Jigsaw];
        traits [Jigsaw];
        properties {
            "orientation" => choice("north_up"; "down_east", "down_north", "down_south", "down_west", "up_east", "up_north", "up_south", "up_west", "west_up", "east_up", "north_up", "south_up"),
        }
        materials ["jigsaw"];
    }
    CraftJukebox: "net.minecraft.world.level.block.JukeboxBlock" {
        interfaces [Jukebox];
        traits [Jukebox];
        properties {
            "has_record" => bool(false),
        }
        materials ["jukebox"];
    }
    CraftKelp: "net.minecraft.world.level.block.KelpBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 25),
        }
        materials ["kelp"];
    }
    CraftLadder: "net.minecraft.world.level.block.LadderBlock" {
        interfaces [Ladder];
        traits [Directional, Ladder, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials ["ladder"];
    }
    CraftLantern: "net.minecraft.world.level.block.LanternBlock" {
        interfaces [Lantern];
        traits [Hangable, Lantern, Waterlogged];
        properties {
            "hanging" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "lantern", "soul_lantern", "waxed_copper_lantern", "waxed_exposed_copper_lantern",
            "waxed_oxidized_copper_lantern", "waxed_weathered_copper_lantern",
        ];
    }
    CraftLayeredCauldron: "net.minecraft.world.level.block.LayeredCauldronBlock" {
        interfaces [Levelled];
        traits [Levelled];
        properties {
            "level" => int(1, 1, 3),
        }
        materials ["powder_snow_cauldron", "water_cauldron"];
    }
    CraftLeafLitter: "net.minecraft.world.level.block.LeafLitterBlock" {
        interfaces [LeafLitter];
        traits [Directional, LeafLitter, Segmentable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "segment_amount" => int(1, 1, 4),
        }
        materials ["leaf_litter"];
    }
    CraftLeaves: "net.minecraft.world.level.block.LeavesBlock" {
        interfaces [Leaves];
        traits [Leaves, Waterlogged];
        properties {
            "distance" => int(7, 1, 7),
            "persistent" => bool(false),
            "waterlogged" => bool(false),
        }
        materials ["spruce_leaves"];
    }
    CraftLectern: "net.minecraft.world.level.block.LecternBlock" {
        interfaces [Lectern];
        traits [Directional, Lectern, Powerable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "has_book" => bool(false),
            "powered" => bool(false),
        }
        materials ["lectern"];
    }
    CraftLever: "net.minecraft.world.level.block.LeverBlock" {
        interfaces [Switch];
        traits [AttachableDirectional, Directional, FaceAttachable, Powerable, Switch];
        properties {
            "face" => choice("wall"; "floor", "wall", "ceiling"),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["lever"];
    }
    CraftLight: "net.minecraft.world.level.block.LightBlock" {
        interfaces [Light];
        traits [Levelled, Light, Waterlogged];
        properties {
            "level" => int(15, 0, 15),
            "waterlogged" => bool(false),
        }
        materials ["light"];
    }
    CraftLightningRod: "net.minecraft.world.level.block.LightningRodBlock" {
        interfaces [LightningRod];
        traits [Directional, LightningRod, Powerable, Waterlogged];
        properties {
            "facing" => choice("up"; "north", "east", "south", "west", "up", "down"),
            "powered" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "waxed_exposed_lightning_rod", "waxed_lightning_rod", "waxed_oxidized_lightning_rod",
            "waxed_weathered_lightning_rod",
        ];
    }
    CraftLiquid: "net.minecraft.world.level.block.LiquidBlock" {
        interfaces [Levelled];
        traits [Levelled];
        properties {
            "level" => int(0, 0, 15),
        }
        materials ["lava", "water"];
    }
    CraftLoom: "net.minecraft.world.level.block.LoomBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["loom"];
    }
    CraftMangroveLeaves: "net.minecraft.world.level.block.MangroveLeavesBlock" {
        interfaces [Leaves];
        traits [Leaves, Waterlogged];
        properties {
            "distance" => int(7, 1, 7),
            "persistent" => bool(false),
            "waterlogged" => bool(false),
        }
        materials ["mangrove_leaves"];
    }
    CraftMangrovePropagule: "net.minecraft.world.level.block.MangrovePropaguleBlock" {
        interfaces [MangrovePropagule];
        traits [Ageable, Hangable, MangrovePropagule, Sapling, Waterlogged];
        properties {
            "age" => int(0, 0, 4),
            "hanging" => bool(false),
            "stage" => int(0, 0, 1),
            "waterlogged" => bool(false),
        }
        materials ["mangrove_propagule"];
    }
    CraftMangroveRoots: "net.minecraft.world.level.block.MangroveRootsBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials ["mangrove_roots"];
    }
    CraftMossyCarpet: "net.minecraft.world.level.block.MossyCarpetBlock" {
        interfaces [MossyCarpet];
        traits [MossyCarpet];
        properties {
            "bottom" => bool(true),
            "east" => choice("none"; "none", "low", "tall"),
            "north" => choice("none"; "none", "low", "tall"),
            "south" => choice("none"; "none", "low", "tall"),
            "west" => choice("none"; "none", "low", "tall"),
        }
        materials ["pale_moss_carpet"];
    }
    CraftMovingPiston: "net.minecraft.world.level.block.piston.MovingPistonBlock" {
        interfaces [TechnicalPiston];
        traits [Directional, TechnicalPiston];
        properties {
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
            "type" => choice("normal"; "normal", "sticky"),
        }
        materials ["moving_piston"];
    }
    CraftMultiface: "net.minecraft.world.level.block.MultifaceBlock" {
        interfaces [ResinClump];
        traits [MultipleFacing, ResinClump, Waterlogged];
        properties {
            "down" => bool(false),
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials ["resin_clump"];
    }
    CraftMycelium: "net.minecraft.world.level.block.MyceliumBlock" {
        interfaces [Snowable];
        traits [Snowable];
        properties {
            "snowy" => bool(false),
        }
        materials ["mycelium"];
    }
    CraftNetherPortal: "net.minecraft.world.level.block.NetherPortalBlock" {
        interfaces [Orientable];
        traits [Orientable];
        properties {
            "axis" => choice("x"; "x", "z"),
        }
        materials ["nether_portal"];
    }
    CraftNetherWart: "net.minecraft.world.level.block.NetherWartBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 3),
        }
        materials ["nether_wart"];
    }
    CraftNoteBlock: "net.minecraft.world.level.block.NoteBlock" {
        interfaces [NoteBlock];
        traits [NoteBlock, Powerable];
        properties {
            "instrument" => choice("harp"; "harp", "basedrum", "snare", "hat", "bass", "flute", "bell", "guitar", "chime", "xylophone", "iron_xylophone", "cow_bell", "didgeridoo", "bit", "banjo", "pling", "trumpet", "trumpet_exposed", "trumpet_oxidized", "trumpet_weathered", "zombie", "skeleton", "creeper", "dragon", "wither_skeleton", "piglin", "custom_head"),
            "note" => int(0, 0, 24),
            "powered" => bool(false),
        }
        materials ["note_block"];
    }
    CraftObserver: "net.minecraft.world.level.block.ObserverBlock" {
        interfaces [Observer];
        traits [Directional, Observer, Powerable];
        properties {
            "facing" => choice("south"; "north", "east", "south", "west", "up", "down"),
            "powered" => bool(false),
        }
        materials ["observer"];
    }
    CraftPiglinWallSkull: "net.minecraft.world.level.block.PiglinWallSkullBlock" {
        interfaces [WallSkull];
        traits [Directional, Powerable, WallSkull];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["piglin_wall_head"];
    }
    CraftPistonBase: "net.minecraft.world.level.block.piston.PistonBaseBlock" {
        interfaces [Piston];
        traits [Directional, Piston];
        properties {
            "extended" => bool(false),
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
        }
        materials ["piston", "sticky_piston"];
    }
    CraftPistonHead: "net.minecraft.world.level.block.piston.PistonHeadBlock" {
        interfaces [PistonHead];
        traits [Directional, PistonHead, TechnicalPiston];
        properties {
            "facing" => choice("north"; "north", "east", "south", "west", "up", "down"),
            "short" => bool(false),
            "type" => choice("normal"; "normal", "sticky"),
        }
        materials ["piston_head"];
    }
    CraftPitcherCrop: "net.minecraft.world.level.block.PitcherCropBlock" {
        interfaces [PitcherCrop];
        traits [Ageable, Bisected, PitcherCrop];
        properties {
            "age" => int(0, 0, 4),
            "half" => choice("lower"; "upper", "lower"),
        }
        materials ["pitcher_crop"];
    }
    CraftPlayerHead: "net.minecraft.world.level.block.PlayerHeadBlock" {
        interfaces [Skull];
        traits [Powerable, Rotatable, Skull];
        properties {
            "powered" => bool(false),
            "rotation" => int(0, 0, 15),
        }
        materials ["player_head"];
    }
    CraftPlayerWallHead: "net.minecraft.world.level.block.PlayerWallHeadBlock" {
        interfaces [WallSkull];
        traits [Directional, Powerable, WallSkull];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["player_wall_head"];
    }
    CraftPointedDripstone: "net.minecraft.world.level.block.PointedDripstoneBlock" {
        interfaces [Speleothem];
        traits [Speleothem, Waterlogged];
        properties {
            "thickness" => choice("tip"; "tip_merge", "tip", "frustum", "middle", "base"),
            "vertical_direction" => choice("up"; "up", "down"),
            "waterlogged" => bool(false),
        }
        materials ["pointed_dripstone"];
    }
    CraftPotato: "net.minecraft.world.level.block.PotatoBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 7),
        }
        materials ["potatoes"];
    }
    CraftPotentSulfur: "net.minecraft.world.level.block.PotentSulfurBlock" {
        interfaces [PotentSulfur];
        traits [PotentSulfur];
        properties {
            "potent_sulfur_state" => choice("dry"; "dry", "wet", "dormant", "erupting", "continuous"),
        }
        materials ["potent_sulfur"];
    }
    CraftPoweredRail: "net.minecraft.world.level.block.PoweredRailBlock" {
        interfaces [RedstoneRail];
        traits [Powerable, Rail, RedstoneRail, Waterlogged];
        properties {
            "powered" => bool(false),
            "shape" => choice("north_south"; "north_south", "east_west", "ascending_east", "ascending_west", "ascending_north", "ascending_south"),
            "waterlogged" => bool(false),
        }
        materials ["activator_rail", "powered_rail"];
    }
    CraftPressurePlate: "net.minecraft.world.level.block.PressurePlateBlock" {
        interfaces [Powerable];
        traits [Powerable];
        properties {
            "powered" => bool(false),
        }
        materials [
            "acacia_pressure_plate", "bamboo_pressure_plate", "birch_pressure_plate", "cherry_pressure_plate",
            "crimson_pressure_plate", "dark_oak_pressure_plate", "jungle_pressure_plate",
            "mangrove_pressure_plate", "oak_pressure_plate", "pale_oak_pressure_plate",
            "polished_blackstone_pressure_plate", "poplar_pressure_plate", "spruce_pressure_plate",
            "stone_pressure_plate", "warped_pressure_plate",
        ];
    }
    CraftRail: "net.minecraft.world.level.block.RailBlock" {
        interfaces [Rail];
        traits [Rail, Waterlogged];
        properties {
            "shape" => choice("north_south"; "north_south", "east_west", "ascending_east", "ascending_west", "ascending_north", "ascending_south", "south_east", "south_west", "north_west", "north_east"),
            "waterlogged" => bool(false),
        }
        materials ["rail"];
    }
    CraftRedStoneOre: "net.minecraft.world.level.block.RedStoneOreBlock" {
        interfaces [Lightable];
        traits [Lightable];
        properties {
            "lit" => bool(false),
        }
        materials ["deepslate_redstone_ore", "redstone_ore"];
    }
    CraftRedstoneLamp: "net.minecraft.world.level.block.RedstoneLampBlock" {
        interfaces [Lightable];
        traits [Lightable];
        properties {
            "lit" => bool(false),
        }
        materials ["redstone_lamp"];
    }
    CraftRedstoneTorch: "net.minecraft.world.level.block.RedstoneTorchBlock" {
        interfaces [Lightable];
        traits [Lightable];
        properties {
            "lit" => bool(true),
        }
        materials ["redstone_torch"];
    }
    CraftRedstoneWallTorch: "net.minecraft.world.level.block.RedstoneWallTorchBlock" {
        interfaces [RedstoneWallTorch];
        traits [Directional, Lightable, RedstoneWallTorch];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "lit" => bool(true),
        }
        materials ["redstone_wall_torch"];
    }
    CraftRedstoneWire: "net.minecraft.world.level.block.RedstoneWireBlock" {
        interfaces [RedstoneWire];
        traits [AnaloguePowerable, RedstoneWire];
        properties {
            "east" => choice("none"; "up", "side", "none"),
            "north" => choice("none"; "up", "side", "none"),
            "power" => int(0, 0, 15),
            "south" => choice("none"; "up", "side", "none"),
            "west" => choice("none"; "up", "side", "none"),
        }
        materials ["redstone_wire"];
    }
    CraftRepeater: "net.minecraft.world.level.block.RepeaterBlock" {
        interfaces [Repeater];
        traits [Directional, Powerable, Repeater];
        properties {
            "delay" => int(1, 1, 4),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "locked" => bool(false),
            "powered" => bool(false),
        }
        materials ["repeater"];
    }
    CraftRespawnAnchor: "net.minecraft.world.level.block.RespawnAnchorBlock" {
        interfaces [RespawnAnchor];
        traits [RespawnAnchor];
        properties {
            "charges" => int(0, 0, 4),
        }
        materials ["respawn_anchor"];
    }
    CraftRotatedPillar: "net.minecraft.world.level.block.RotatedPillarBlock" {
        interfaces [Orientable];
        traits [Orientable];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
        }
        materials [
            "acacia_log", "acacia_wood", "bamboo_block", "basalt", "birch_log", "birch_wood", "bone_block",
            "cherry_log", "cherry_wood", "crimson_hyphae", "crimson_stem", "dark_oak_log", "dark_oak_wood",
            "deepslate", "jungle_log", "jungle_wood", "mangrove_log", "mangrove_wood", "muddy_mangrove_roots",
            "oak_log", "oak_wood", "ochre_froglight", "pale_oak_log", "pale_oak_wood",
            "pearlescent_froglight", "polished_basalt", "poplar_log", "poplar_wood", "purpur_pillar",
            "quartz_pillar", "spruce_log", "spruce_wood", "stripped_acacia_log", "stripped_acacia_wood",
            "stripped_bamboo_block", "stripped_birch_log", "stripped_birch_wood", "stripped_cherry_log",
            "stripped_cherry_wood", "stripped_crimson_hyphae", "stripped_crimson_stem",
            "stripped_dark_oak_log", "stripped_dark_oak_wood", "stripped_jungle_log", "stripped_jungle_wood",
            "stripped_mangrove_log", "stripped_mangrove_wood", "stripped_oak_log", "stripped_oak_wood",
            "stripped_pale_oak_log", "stripped_pale_oak_wood", "stripped_poplar_log", "stripped_poplar_wood",
            "stripped_spruce_log", "stripped_spruce_wood", "stripped_warped_hyphae", "stripped_warped_stem",
            "verdant_froglight", "warped_hyphae", "warped_stem",
        ];
    }
    CraftSapling: "net.minecraft.world.level.block.SaplingBlock" {
        interfaces [Sapling];
        traits [Sapling];
        properties {
            "stage" => int(0, 0, 1),
        }
        materials [
            "acacia_sapling", "birch_sapling", "cherry_sapling", "dark_oak_sapling", "jungle_sapling",
            "oak_sapling", "pale_oak_sapling", "poplar_sapling", "spruce_sapling",
        ];
    }
    CraftScaffolding: "net.minecraft.world.level.block.ScaffoldingBlock" {
        interfaces [Scaffolding];
        traits [Scaffolding, Waterlogged];
        properties {
            "bottom" => bool(false),
            "distance" => int(7, 0, 7),
            "waterlogged" => bool(false),
        }
        materials ["scaffolding"];
    }
    CraftSculkCatalyst: "net.minecraft.world.level.block.SculkCatalystBlock" {
        interfaces [SculkCatalyst];
        traits [SculkCatalyst];
        properties {
            "bloom" => bool(false),
        }
        materials ["sculk_catalyst"];
    }
    CraftSculkSensor: "net.minecraft.world.level.block.SculkSensorBlock" {
        interfaces [SculkSensor];
        traits [AnaloguePowerable, SculkSensor, Waterlogged];
        properties {
            "power" => int(0, 0, 15),
            "sculk_sensor_phase" => choice("inactive"; "inactive", "active", "cooldown"),
            "waterlogged" => bool(false),
        }
        materials ["sculk_sensor"];
    }
    CraftSculkShrieker: "net.minecraft.world.level.block.SculkShriekerBlock" {
        interfaces [SculkShrieker];
        traits [SculkShrieker, Waterlogged];
        properties {
            "can_summon" => bool(false),
            "shrieking" => bool(false),
            "waterlogged" => bool(false),
        }
        materials ["sculk_shrieker"];
    }
    CraftSculkVein: "net.minecraft.world.level.block.SculkVeinBlock" {
        interfaces [SculkVein];
        traits [MultipleFacing, SculkVein, Waterlogged];
        properties {
            "down" => bool(false),
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials ["sculk_vein"];
    }
    CraftSeaPickle: "net.minecraft.world.level.block.SeaPickleBlock" {
        interfaces [SeaPickle];
        traits [SeaPickle, Waterlogged];
        properties {
            "pickles" => int(1, 1, 4),
            "waterlogged" => bool(true),
        }
        materials ["sea_pickle"];
    }
    CraftShelf: "net.minecraft.world.level.block.ShelfBlock" {
        interfaces [Shelf];
        traits [Directional, Powerable, Shelf, SideChaining, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
            "side_chain" => choice("unconnected"; "unconnected", "right", "center", "left"),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_shelf", "bamboo_shelf", "birch_shelf", "cherry_shelf", "crimson_shelf", "dark_oak_shelf",
            "jungle_shelf", "mangrove_shelf", "oak_shelf", "pale_oak_shelf", "poplar_shelf", "spruce_shelf",
            "warped_shelf",
        ];
    }
    CraftShelfMushroom: "net.minecraft.world.level.block.ShelfMushroomBlock" {
        interfaces [ShelfMushroom];
        traits [Ageable, Directional, ShelfMushroom];
        properties {
            "age" => int(0, 0, 1),
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["shelf_mushroom"];
    }
    CraftShulkerBox: "net.minecraft.world.level.block.ShulkerBoxBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("up"; "north", "east", "south", "west", "up", "down"),
        }
        materials [
            "black_shulker_box", "blue_shulker_box", "brown_shulker_box", "cyan_shulker_box",
            "gray_shulker_box", "green_shulker_box", "light_blue_shulker_box", "light_gray_shulker_box",
            "lime_shulker_box", "magenta_shulker_box", "orange_shulker_box", "pink_shulker_box",
            "purple_shulker_box", "red_shulker_box", "shulker_box", "white_shulker_box", "yellow_shulker_box",
        ];
    }
    CraftSkull: "net.minecraft.world.level.block.SkullBlock" {
        interfaces [Skull];
        traits [Powerable, Rotatable, Skull];
        properties {
            "powered" => bool(false),
            "rotation" => int(0, 0, 15),
        }
        materials ["creeper_head", "dragon_head", "piglin_head", "skeleton_skull", "zombie_head"];
    }
    CraftSlab: "net.minecraft.world.level.block.SlabBlock" {
        interfaces [Slab];
        traits [Slab, Waterlogged];
        properties {
            "type" => choice("bottom"; "top", "bottom", "double"),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_slab", "andesite_slab", "bamboo_mosaic_slab", "bamboo_slab", "birch_slab",
            "black_concrete_slab", "black_wool_slab", "blackstone_slab", "blue_concrete_slab",
            "blue_wool_slab", "brick_slab", "brown_concrete_slab", "brown_wool_slab", "cherry_slab",
            "cinnabar_brick_slab", "cinnabar_slab", "cobbled_deepslate_slab", "cobblestone_slab",
            "crimson_slab", "cut_red_sandstone_slab", "cut_sandstone_slab", "cyan_concrete_slab",
            "cyan_wool_slab", "dark_oak_slab", "dark_prismarine_slab", "deepslate_brick_slab",
            "deepslate_tile_slab", "diorite_slab", "end_stone_brick_slab", "granite_slab",
            "gray_concrete_slab", "gray_wool_slab", "green_concrete_slab", "green_wool_slab", "jungle_slab",
            "light_blue_concrete_slab", "light_blue_wool_slab", "light_gray_concrete_slab",
            "light_gray_wool_slab", "lime_concrete_slab", "lime_wool_slab", "magenta_concrete_slab",
            "magenta_wool_slab", "mangrove_slab", "mossy_cobblestone_slab", "mossy_stone_brick_slab",
            "mud_brick_slab", "nether_brick_slab", "oak_slab", "orange_concrete_slab", "orange_wool_slab",
            "pale_oak_slab", "petrified_oak_slab", "pink_concrete_slab", "pink_wool_slab",
            "polished_andesite_slab", "polished_blackstone_brick_slab", "polished_blackstone_slab",
            "polished_cinnabar_slab", "polished_deepslate_slab", "polished_diorite_slab",
            "polished_granite_slab", "polished_sulfur_slab", "polished_tuff_slab", "poplar_slab",
            "prismarine_brick_slab", "prismarine_slab", "purple_concrete_slab", "purple_wool_slab",
            "purpur_slab", "quartz_slab", "red_concrete_slab", "red_nether_brick_slab", "red_sandstone_slab",
            "red_wool_slab", "resin_brick_slab", "sandstone_slab", "smooth_quartz_slab",
            "smooth_red_sandstone_slab", "smooth_sandstone_slab", "smooth_stone_slab", "spruce_slab",
            "stone_brick_slab", "stone_slab", "sulfur_brick_slab", "sulfur_slab", "tuff_brick_slab",
            "tuff_slab", "warped_slab", "waxed_cut_copper_slab", "waxed_exposed_cut_copper_slab",
            "waxed_oxidized_cut_copper_slab", "waxed_weathered_cut_copper_slab", "white_concrete_slab",
            "white_wool_slab", "yellow_concrete_slab", "yellow_wool_slab",
        ];
    }
    CraftSmallDripleaf: "net.minecraft.world.level.block.SmallDripleafBlock" {
        interfaces [SmallDripleaf];
        traits [Bisected, Directional, Dripleaf, SmallDripleaf, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("lower"; "upper", "lower"),
            "waterlogged" => bool(false),
        }
        materials ["small_dripleaf"];
    }
    CraftSmoker: "net.minecraft.world.level.block.SmokerBlock" {
        interfaces [Furnace];
        traits [Directional, Furnace, Lightable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "lit" => bool(false),
        }
        materials ["smoker"];
    }
    CraftSnifferEgg: "net.minecraft.world.level.block.SnifferEggBlock" {
        interfaces [Hatchable];
        traits [Hatchable];
        properties {
            "hatch" => int(0, 0, 2),
        }
        materials ["sniffer_egg"];
    }
    CraftSnowLayer: "net.minecraft.world.level.block.SnowLayerBlock" {
        interfaces [Snow];
        traits [Snow];
        properties {
            "layers" => int(1, 1, 8),
        }
        materials ["snow"];
    }
    CraftSnowy: "net.minecraft.world.level.block.SnowyBlock" {
        interfaces [Snowable];
        traits [Snowable];
        properties {
            "snowy" => bool(false),
        }
        materials ["podzol"];
    }
    CraftStainedGlassPane: "net.minecraft.world.level.block.StainedGlassPaneBlock" {
        interfaces [GlassPane];
        traits [GlassPane, MultipleFacing, Waterlogged];
        properties {
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials [
            "black_stained_glass_pane", "blue_stained_glass_pane", "brown_stained_glass_pane",
            "cyan_stained_glass_pane", "gray_stained_glass_pane", "green_stained_glass_pane",
            "light_blue_stained_glass_pane", "light_gray_stained_glass_pane", "lime_stained_glass_pane",
            "magenta_stained_glass_pane", "orange_stained_glass_pane", "pink_stained_glass_pane",
            "purple_stained_glass_pane", "red_stained_glass_pane", "white_stained_glass_pane",
            "yellow_stained_glass_pane",
        ];
    }
    CraftStair: "net.minecraft.world.level.block.StairBlock" {
        interfaces [Stairs];
        traits [Bisected, Directional, Stairs, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("bottom"; "top", "bottom"),
            "shape" => choice("straight"; "straight", "inner_left", "inner_right", "outer_left", "outer_right"),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_stairs", "andesite_stairs", "bamboo_mosaic_stairs", "bamboo_stairs", "birch_stairs",
            "black_concrete_stairs", "black_wool_stairs", "blackstone_stairs", "blue_concrete_stairs",
            "blue_wool_stairs", "brick_stairs", "brown_concrete_stairs", "brown_wool_stairs", "cherry_stairs",
            "cinnabar_brick_stairs", "cinnabar_stairs", "cobbled_deepslate_stairs", "cobblestone_stairs",
            "crimson_stairs", "cyan_concrete_stairs", "cyan_wool_stairs", "dark_oak_stairs",
            "dark_prismarine_stairs", "deepslate_brick_stairs", "deepslate_tile_stairs", "diorite_stairs",
            "end_stone_brick_stairs", "granite_stairs", "gray_concrete_stairs", "gray_wool_stairs",
            "green_concrete_stairs", "green_wool_stairs", "jungle_stairs", "light_blue_concrete_stairs",
            "light_blue_wool_stairs", "light_gray_concrete_stairs", "light_gray_wool_stairs",
            "lime_concrete_stairs", "lime_wool_stairs", "magenta_concrete_stairs", "magenta_wool_stairs",
            "mangrove_stairs", "mossy_cobblestone_stairs", "mossy_stone_brick_stairs", "mud_brick_stairs",
            "nether_brick_stairs", "oak_stairs", "orange_concrete_stairs", "orange_wool_stairs",
            "pale_oak_stairs", "pink_concrete_stairs", "pink_wool_stairs", "polished_andesite_stairs",
            "polished_blackstone_brick_stairs", "polished_blackstone_stairs", "polished_cinnabar_stairs",
            "polished_deepslate_stairs", "polished_diorite_stairs", "polished_granite_stairs",
            "polished_sulfur_stairs", "polished_tuff_stairs", "poplar_stairs", "prismarine_brick_stairs",
            "prismarine_stairs", "purple_concrete_stairs", "purple_wool_stairs", "purpur_stairs",
            "quartz_stairs", "red_concrete_stairs", "red_nether_brick_stairs", "red_sandstone_stairs",
            "red_wool_stairs", "resin_brick_stairs", "sandstone_stairs", "smooth_quartz_stairs",
            "smooth_red_sandstone_stairs", "smooth_sandstone_stairs", "spruce_stairs", "stone_brick_stairs",
            "stone_stairs", "sulfur_brick_stairs", "sulfur_stairs", "tuff_brick_stairs", "tuff_stairs",
            "warped_stairs", "waxed_cut_copper_stairs", "waxed_exposed_cut_copper_stairs",
            "waxed_oxidized_cut_copper_stairs", "waxed_weathered_cut_copper_stairs", "white_concrete_stairs",
            "white_wool_stairs", "yellow_concrete_stairs", "yellow_wool_stairs",
        ];
    }
    CraftStandingSign: "net.minecraft.world.level.block.StandingSignBlock" {
        interfaces [Sign];
        traits [Rotatable, Sign, Waterlogged];
        properties {
            "rotation" => int(8, 0, 15),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_sign", "bamboo_sign", "birch_sign", "cherry_sign", "crimson_sign", "dark_oak_sign",
            "jungle_sign", "mangrove_sign", "oak_sign", "pale_oak_sign", "poplar_sign", "spruce_sign",
            "warped_sign",
        ];
    }
    CraftStem: "net.minecraft.world.level.block.StemBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 7),
        }
        materials ["melon_stem", "pumpkin_stem"];
    }
    CraftStonecutter: "net.minecraft.world.level.block.StonecutterBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["stonecutter"];
    }
    CraftStrawBed: "net.minecraft.world.level.block.StrawBedBlock" {
        interfaces [Bed];
        traits [Bed, Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "occupied" => bool(false),
            "part" => choice("foot"; "head", "foot"),
        }
        materials ["straw_bed"];
    }
    CraftStructureBlock: "net.minecraft.world.level.block.StructureBlock" {
        interfaces [StructureBlock];
        traits [StructureBlock];
        properties {
            "mode" => choice("load"; "save", "load", "corner", "data"),
        }
        materials ["structure_block"];
    }
    CraftSugarCane: "net.minecraft.world.level.block.SugarCaneBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 15),
        }
        materials ["sugar_cane"];
    }
    CraftSulfurSpike: "net.minecraft.world.level.block.SulfurSpikeBlock" {
        interfaces [Speleothem];
        traits [Speleothem, Waterlogged];
        properties {
            "thickness" => choice("tip"; "tip_merge", "tip", "frustum", "middle", "base"),
            "vertical_direction" => choice("up"; "up", "down"),
            "waterlogged" => bool(false),
        }
        materials ["sulfur_spike"];
    }
    CraftSweetBerryBush: "net.minecraft.world.level.block.SweetBerryBushBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 3),
        }
        materials ["sweet_berry_bush"];
    }
    CraftTallFlower: "net.minecraft.world.level.block.TallFlowerBlock" {
        interfaces [Bisected];
        traits [Bisected];
        properties {
            "half" => choice("lower"; "upper", "lower"),
        }
        materials ["lilac", "peony", "rose_bush", "sunflower"];
    }
    CraftTallSeagrass: "net.minecraft.world.level.block.TallSeagrassBlock" {
        interfaces [Bisected];
        traits [Bisected];
        properties {
            "half" => choice("lower"; "upper", "lower"),
        }
        materials ["tall_seagrass"];
    }
    CraftTarget: "net.minecraft.world.level.block.TargetBlock" {
        interfaces [AnaloguePowerable];
        traits [AnaloguePowerable];
        properties {
            "power" => int(0, 0, 15),
        }
        materials ["target"];
    }
    CraftTestBlock: "net.minecraft.world.level.block.TestBlock" {
        interfaces [TestBlock];
        traits [TestBlock];
        properties {
            "mode" => choice("start"; "start", "log", "fail", "accept"),
        }
        materials ["test_block"];
    }
    CraftTintedParticleLeaves: "net.minecraft.world.level.block.TintedParticleLeavesBlock" {
        interfaces [Leaves];
        traits [Leaves, Waterlogged];
        properties {
            "distance" => int(7, 1, 7),
            "persistent" => bool(false),
            "waterlogged" => bool(false),
        }
        materials ["acacia_leaves", "birch_leaves", "dark_oak_leaves", "jungle_leaves", "oak_leaves"];
    }
    CraftTnt: "net.minecraft.world.level.block.TntBlock" {
        interfaces [TNT];
        traits [TNT];
        properties {
            "unstable" => bool(false),
        }
        materials ["tnt"];
    }
    CraftTorchflowerCrop: "net.minecraft.world.level.block.TorchflowerCropBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 1),
        }
        materials ["torchflower_crop"];
    }
    CraftTrapDoor: "net.minecraft.world.level.block.TrapDoorBlock" {
        interfaces [TrapDoor];
        traits [Bisected, Directional, Openable, Powerable, TrapDoor, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("bottom"; "top", "bottom"),
            "open" => bool(false),
            "powered" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_trapdoor", "bamboo_trapdoor", "birch_trapdoor", "cherry_trapdoor", "crimson_trapdoor",
            "dark_oak_trapdoor", "iron_trapdoor", "jungle_trapdoor", "mangrove_trapdoor", "oak_trapdoor",
            "pale_oak_trapdoor", "poplar_trapdoor", "spruce_trapdoor", "warped_trapdoor",
            "waxed_copper_trapdoor", "waxed_exposed_copper_trapdoor", "waxed_oxidized_copper_trapdoor",
            "waxed_weathered_copper_trapdoor",
        ];
    }
    CraftTrappedChest: "net.minecraft.world.level.block.TrappedChestBlock" {
        interfaces [Chest];
        traits [Chest, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "type" => choice("single"; "single", "left", "right"),
            "waterlogged" => bool(false),
        }
        materials ["trapped_chest"];
    }
    CraftTrialSpawner: "net.minecraft.world.level.block.TrialSpawnerBlock" {
        interfaces [TrialSpawner];
        traits [TrialSpawner];
        properties {
            "ominous" => bool(false),
            "trial_spawner_state" => choice("inactive"; "inactive", "waiting_for_players", "active", "waiting_for_reward_ejection", "ejecting_reward", "cooldown"),
        }
        materials ["trial_spawner"];
    }
    CraftTripWire: "net.minecraft.world.level.block.TripWireBlock" {
        interfaces [Tripwire];
        traits [Attachable, MultipleFacing, Powerable, Tripwire];
        properties {
            "attached" => bool(false),
            "disarmed" => bool(false),
            "east" => bool(false),
            "north" => bool(false),
            "powered" => bool(false),
            "south" => bool(false),
            "west" => bool(false),
        }
        materials ["tripwire"];
    }
    CraftTripWireHook: "net.minecraft.world.level.block.TripWireHookBlock" {
        interfaces [TripwireHook];
        traits [Attachable, Directional, Powerable, TripwireHook];
        properties {
            "attached" => bool(false),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["tripwire_hook"];
    }
    CraftTurtleEgg: "net.minecraft.world.level.block.TurtleEggBlock" {
        interfaces [TurtleEgg];
        traits [Hatchable, TurtleEgg];
        properties {
            "eggs" => int(1, 1, 4),
            "hatch" => int(0, 0, 2),
        }
        materials ["turtle_egg"];
    }
    CraftTwistingVines: "net.minecraft.world.level.block.TwistingVinesBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 25),
        }
        materials ["twisting_vines"];
    }
    CraftUntintedParticleLeaves: "net.minecraft.world.level.block.UntintedParticleLeavesBlock" {
        interfaces [Leaves];
        traits [Leaves, Waterlogged];
        properties {
            "distance" => int(7, 1, 7),
            "persistent" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "azalea_leaves", "cherry_leaves", "flowering_azalea_leaves", "orange_poplar_leaves",
            "pale_oak_leaves", "red_poplar_leaves", "yellow_poplar_leaves",
        ];
    }
    CraftVault: "net.minecraft.world.level.block.VaultBlock" {
        interfaces [Vault];
        traits [Directional, Vault];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "ominous" => bool(false),
            "vault_state" => choice("inactive"; "inactive", "active", "unlocking", "ejecting"),
        }
        materials ["vault"];
    }
    CraftVine: "net.minecraft.world.level.block.VineBlock" {
        interfaces [MultipleFacing];
        traits [MultipleFacing];
        properties {
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "up" => bool(false),
            "west" => bool(false),
        }
        materials ["vine"];
    }
    CraftWall: "net.minecraft.world.level.block.WallBlock" {
        interfaces [Wall];
        traits [Wall, Waterlogged];
        properties {
            "east" => choice("none"; "none", "low", "tall"),
            "north" => choice("none"; "none", "low", "tall"),
            "south" => choice("none"; "none", "low", "tall"),
            "up" => bool(true),
            "waterlogged" => bool(false),
            "west" => choice("none"; "none", "low", "tall"),
        }
        materials [
            "andesite_wall", "blackstone_wall", "brick_wall", "cinnabar_brick_wall", "cinnabar_wall",
            "cobbled_deepslate_wall", "cobblestone_wall", "deepslate_brick_wall", "deepslate_tile_wall",
            "diorite_wall", "end_stone_brick_wall", "granite_wall", "mossy_cobblestone_wall",
            "mossy_stone_brick_wall", "mud_brick_wall", "nether_brick_wall", "polished_blackstone_brick_wall",
            "polished_blackstone_wall", "polished_cinnabar_wall", "polished_deepslate_wall",
            "polished_sulfur_wall", "polished_tuff_wall", "prismarine_wall", "red_nether_brick_wall",
            "red_sandstone_wall", "resin_brick_wall", "sandstone_wall", "stone_brick_wall",
            "sulfur_brick_wall", "sulfur_wall", "tuff_brick_wall", "tuff_wall",
        ];
    }
    CraftWallBanner: "net.minecraft.world.level.block.WallBannerBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials [
            "black_wall_banner", "blue_wall_banner", "brown_wall_banner", "cyan_wall_banner",
            "gray_wall_banner", "green_wall_banner", "light_blue_wall_banner", "light_gray_wall_banner",
            "lime_wall_banner", "magenta_wall_banner", "orange_wall_banner", "pink_wall_banner",
            "purple_wall_banner", "red_wall_banner", "white_wall_banner", "yellow_wall_banner",
        ];
    }
    CraftWallHangingSign: "net.minecraft.world.level.block.WallHangingSignBlock" {
        interfaces [WallHangingSign];
        traits [Directional, WallHangingSign, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_wall_hanging_sign", "bamboo_wall_hanging_sign", "birch_wall_hanging_sign",
            "cherry_wall_hanging_sign", "crimson_wall_hanging_sign", "dark_oak_wall_hanging_sign",
            "jungle_wall_hanging_sign", "mangrove_wall_hanging_sign", "oak_wall_hanging_sign",
            "pale_oak_wall_hanging_sign", "poplar_wall_hanging_sign", "spruce_wall_hanging_sign",
            "warped_wall_hanging_sign",
        ];
    }
    CraftWallSign: "net.minecraft.world.level.block.WallSignBlock" {
        interfaces [WallSign];
        traits [Directional, WallSign, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials [
            "acacia_wall_sign", "bamboo_wall_sign", "birch_wall_sign", "cherry_wall_sign",
            "crimson_wall_sign", "dark_oak_wall_sign", "jungle_wall_sign", "mangrove_wall_sign",
            "oak_wall_sign", "pale_oak_wall_sign", "poplar_wall_sign", "spruce_wall_sign", "warped_wall_sign",
        ];
    }
    CraftWallSkull: "net.minecraft.world.level.block.WallSkullBlock" {
        interfaces [WallSkull];
        traits [Directional, Powerable, WallSkull];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["creeper_wall_head", "dragon_wall_head", "skeleton_wall_skull", "zombie_wall_head"];
    }
    CraftWallTorch: "net.minecraft.world.level.block.WallTorchBlock" {
        interfaces [Directional];
        traits [Directional];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
        }
        materials ["copper_wall_torch", "soul_wall_torch", "wall_torch"];
    }
    CraftWaterloggedTransparent: "net.minecraft.world.level.block.WaterloggedTransparentBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials [
            "waxed_copper_grate", "waxed_exposed_copper_grate", "waxed_oxidized_copper_grate",
            "waxed_weathered_copper_grate",
        ];
    }
    CraftWeatheringCopperBars: "net.minecraft.world.level.block.WeatheringCopperBarsBlock" {
        interfaces [Fence];
        traits [Fence, MultipleFacing, Waterlogged];
        properties {
            "east" => bool(false),
            "north" => bool(false),
            "south" => bool(false),
            "waterlogged" => bool(false),
            "west" => bool(false),
        }
        materials ["copper_bars", "exposed_copper_bars", "oxidized_copper_bars", "weathered_copper_bars"];
    }
    CraftWeatheringCopperBulb: "net.minecraft.world.level.block.WeatheringCopperBulbBlock" {
        interfaces [CopperBulb];
        traits [CopperBulb, Lightable, Powerable];
        properties {
            "lit" => bool(false),
            "powered" => bool(false),
        }
        materials ["copper_bulb", "exposed_copper_bulb", "oxidized_copper_bulb", "weathered_copper_bulb"];
    }
    CraftWeatheringCopperChain: "net.minecraft.world.level.block.WeatheringCopperChainBlock" {
        interfaces [Chain];
        traits [Chain, Orientable, Waterlogged];
        properties {
            "axis" => choice("y"; "x", "y", "z"),
            "waterlogged" => bool(false),
        }
        materials [
            "copper_chain", "exposed_copper_chain", "oxidized_copper_chain", "weathered_copper_chain",
        ];
    }
    CraftWeatheringCopperChest: "net.minecraft.world.level.block.WeatheringCopperChestBlock" {
        interfaces [Chest];
        traits [Chest, Directional, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "type" => choice("single"; "single", "left", "right"),
            "waterlogged" => bool(false),
        }
        materials [
            "copper_chest", "exposed_copper_chest", "oxidized_copper_chest", "weathered_copper_chest",
        ];
    }
    CraftWeatheringCopperDoor: "net.minecraft.world.level.block.WeatheringCopperDoorBlock" {
        interfaces [Door];
        traits [Bisected, Directional, Door, Openable, Powerable];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("lower"; "upper", "lower"),
            "hinge" => choice("left"; "left", "right"),
            "open" => bool(false),
            "powered" => bool(false),
        }
        materials ["copper_door", "exposed_copper_door", "oxidized_copper_door", "weathered_copper_door"];
    }
    CraftWeatheringCopperGolemStatue: "net.minecraft.world.level.block.WeatheringCopperGolemStatueBlock" {
        interfaces [CopperGolemStatue];
        traits [CopperGolemStatue, Directional, Waterlogged];
        properties {
            "copper_golem_pose" => choice("standing"; "standing", "sitting", "running", "star"),
            "facing" => choice("north"; "north", "south", "west", "east"),
            "waterlogged" => bool(false),
        }
        materials [
            "copper_golem_statue", "exposed_copper_golem_statue", "oxidized_copper_golem_statue",
            "weathered_copper_golem_statue",
        ];
    }
    CraftWeatheringCopperGrate: "net.minecraft.world.level.block.WeatheringCopperGrateBlock" {
        interfaces [Waterlogged];
        traits [Waterlogged];
        properties {
            "waterlogged" => bool(false),
        }
        materials [
            "copper_grate", "exposed_copper_grate", "oxidized_copper_grate", "weathered_copper_grate",
        ];
    }
    CraftWeatheringCopperSlab: "net.minecraft.world.level.block.WeatheringCopperSlabBlock" {
        interfaces [Slab];
        traits [Slab, Waterlogged];
        properties {
            "type" => choice("bottom"; "top", "bottom", "double"),
            "waterlogged" => bool(false),
        }
        materials [
            "cut_copper_slab", "exposed_cut_copper_slab", "oxidized_cut_copper_slab",
            "weathered_cut_copper_slab",
        ];
    }
    CraftWeatheringCopperStair: "net.minecraft.world.level.block.WeatheringCopperStairBlock" {
        interfaces [Stairs];
        traits [Bisected, Directional, Stairs, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("bottom"; "top", "bottom"),
            "shape" => choice("straight"; "straight", "inner_left", "inner_right", "outer_left", "outer_right"),
            "waterlogged" => bool(false),
        }
        materials [
            "cut_copper_stairs", "exposed_cut_copper_stairs", "oxidized_cut_copper_stairs",
            "weathered_cut_copper_stairs",
        ];
    }
    CraftWeatheringCopperTrapDoor: "net.minecraft.world.level.block.WeatheringCopperTrapDoorBlock" {
        interfaces [TrapDoor];
        traits [Bisected, Directional, Openable, Powerable, TrapDoor, Waterlogged];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "half" => choice("bottom"; "top", "bottom"),
            "open" => bool(false),
            "powered" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "copper_trapdoor", "exposed_copper_trapdoor", "oxidized_copper_trapdoor",
            "weathered_copper_trapdoor",
        ];
    }
    CraftWeatheringLantern: "net.minecraft.world.level.block.WeatheringLanternBlock" {
        interfaces [Lantern];
        traits [Hangable, Lantern, Waterlogged];
        properties {
            "hanging" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "copper_lantern", "exposed_copper_lantern", "oxidized_copper_lantern", "weathered_copper_lantern",
        ];
    }
    CraftWeatheringLightningRod: "net.minecraft.world.level.block.WeatheringLightningRodBlock" {
        interfaces [LightningRod];
        traits [Directional, LightningRod, Powerable, Waterlogged];
        properties {
            "facing" => choice("up"; "north", "east", "south", "west", "up", "down"),
            "powered" => bool(false),
            "waterlogged" => bool(false),
        }
        materials [
            "exposed_lightning_rod", "lightning_rod", "oxidized_lightning_rod", "weathered_lightning_rod",
        ];
    }
    CraftWeepingVines: "net.minecraft.world.level.block.WeepingVinesBlock" {
        interfaces [Ageable];
        traits [Ageable];
        properties {
            "age" => int(0, 0, 25),
        }
        materials ["weeping_vines"];
    }
    CraftWeightedPressurePlate: "net.minecraft.world.level.block.WeightedPressurePlateBlock" {
        interfaces [AnaloguePowerable];
        traits [AnaloguePowerable];
        properties {
            "power" => int(0, 0, 15),
        }
        materials ["heavy_weighted_pressure_plate", "light_weighted_pressure_plate"];
    }
    CraftWitherSkull: "net.minecraft.world.level.block.WitherSkullBlock" {
        interfaces [Skull];
        traits [Powerable, Rotatable, Skull];
        properties {
            "powered" => bool(false),
            "rotation" => int(0, 0, 15),
        }
        materials ["wither_skeleton_skull"];
    }
    CraftWitherWallSkull: "net.minecraft.world.level.block.WitherWallSkullBlock" {
        interfaces [WallSkull];
        traits [Directional, Powerable, WallSkull];
        properties {
            "facing" => choice("north"; "north", "south", "west", "east"),
            "powered" => bool(false),
        }
        materials ["wither_skeleton_wall_skull"];
    }
}

type MaterialEntry = (&'static str, &'static ClassDescriptor);

static BY_MATERIAL: LazyLock<BTreeMap<&'static str, MaterialEntry>> = LazyLock::new(|| {
    CLASSES
        .iter()
        .flat_map(|class| {
            class
                .materials
                .iter()
                .map(move |&id| (&id["minecraft:".len()..], (id, class)))
        })
        .collect()
});

pub fn class_by_name(name: &str) -> Option<&'static ClassDescriptor> {
    let index = CLASSES
        .binary_search_by_key(&name, |class| class.name)
        .ok()?;
    CLASSES.get(index)
}

pub fn class_for_material(id: &str) -> Option<&'static ClassDescriptor> {
    material_entry(id).map(|(_, class)| class)
}

pub(super) fn material_entry(id: &str) -> Option<MaterialEntry> {
    let path = id
        .strip_prefix("minecraft:")
        .or_else(|| id.strip_prefix(':'))
        .unwrap_or(id);
    BY_MATERIAL.get(path).copied()
}
