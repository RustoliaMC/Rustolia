// Declarations from the pinned Bukkit entity package.

java_enum! { AbstractArrowPickupStatus {
    Disallowed => "DISALLOWED",
    Allowed => "ALLOWED",
    CreativeOnly => "CREATIVE_ONLY",
} }

java_enum! { AbstractArrowPickupRule {
    Disallowed => "DISALLOWED",
    Allowed => "ALLOWED",
    CreativeOnly => "CREATIVE_ONLY",
} }

java_enum! { ArmadilloState {
    Idle => "IDLE",
    Rolling => "ROLLING",
    Scared => "SCARED",
    Unrolling => "UNROLLING",
} }

java_enum! { ArmorStandLockType {
    AddingOrChanging => "ADDING_OR_CHANGING",
    RemovingOrChanging => "REMOVING_OR_CHANGING",
    Adding => "ADDING",
} }

java_enum! { AxolotlVariant {
    Lucy => "LUCY",
    Wild => "WILD",
    Gold => "GOLD",
    Cyan => "CYAN",
    Blue => "BLUE",
} }

java_enum! { BoatType {
    Oak => "OAK",
    Spruce => "SPRUCE",
    Birch => "BIRCH",
    Jungle => "JUNGLE",
    Acacia => "ACACIA",
    Cherry => "CHERRY",
    DarkOak => "DARK_OAK",
    Mangrove => "MANGROVE",
    Bamboo => "BAMBOO",
} }

java_enum! { BoatStatus {
    NotInWorld => "NOT_IN_WORLD",
    InWater => "IN_WATER",
    UnderWater => "UNDER_WATER",
    UnderFlowingWater => "UNDER_FLOWING_WATER",
    OnLand => "ON_LAND",
    InAir => "IN_AIR",
} }

registry_type! { CatType {
    ALL_BLACK => "all_black",
    BLACK => "black",
    BRITISH_SHORTHAIR => "british_shorthair",
    CALICO => "calico",
    JELLIE => "jellie",
    PERSIAN => "persian",
    RAGDOLL => "ragdoll",
    RED => "red",
    SIAMESE => "siamese",
    TABBY => "tabby",
    WHITE => "white",
} }

registry_type! { CatSoundVariant {
    CLASSIC => "classic",
    ROYAL => "royal",
} }

registry_type! { ChickenVariant {
    COLD => "cold",
    TEMPERATE => "temperate",
    WARM => "warm",
} }

registry_type! { ChickenSoundVariant {
    CLASSIC => "classic",
    PICKY => "picky",
} }

java_enum! { CopperGolemState {
    Idle => "IDLE",
    GettingItem => "GETTING_ITEM",
    GettingNoItem => "GETTING_NO_ITEM",
    DroppingItem => "DROPPING_ITEM",
    DroppingNoItem => "DROPPING_NO_ITEM",
} }

registry_type! { CowVariant {
    COLD => "cold",
    TEMPERATE => "temperate",
    WARM => "warm",
} }

registry_type! { CowSoundVariant {
    CLASSIC => "classic",
    MOODY => "moody",
} }

java_enum! { DisplayBillboard {
    Fixed => "FIXED",
    Vertical => "VERTICAL",
    Horizontal => "HORIZONTAL",
    Center => "CENTER",
} }

java_enum! { EnderDragonPhase {
    Circling => "CIRCLING",
    Strafing => "STRAFING",
    FlyToPortal => "FLY_TO_PORTAL",
    LandOnPortal => "LAND_ON_PORTAL",
    LeavePortal => "LEAVE_PORTAL",
    BreathAttack => "BREATH_ATTACK",
    SearchForBreathAttackTarget => "SEARCH_FOR_BREATH_ATTACK_TARGET",
    RoarBeforeAttack => "ROAR_BEFORE_ATTACK",
    ChargePlayer => "CHARGE_PLAYER",
    Dying => "DYING",
    Hover => "HOVER",
} }

java_enum! { EntityCategory {
    None => "NONE",
    Undead => "UNDEAD",
    Arthropod => "ARTHROPOD",
    Illager => "ILLAGER",
    Water => "WATER",
} }

java_enum! { EvokerSpell {
    None => "NONE",
    Summon => "SUMMON",
    Fangs => "FANGS",
    Wololo => "WOLOLO",
    Disappear => "DISAPPEAR",
    Blindness => "BLINDNESS",
} }

java_enum! { ExperienceOrbSpawnReason {
    PlayerDeath => "PLAYER_DEATH",
    EntityDeath => "ENTITY_DEATH",
    Furnace => "FURNACE",
    Breed => "BREED",
    VillagerTrade => "VILLAGER_TRADE",
    Fishing => "FISHING",
    BlockBreak => "BLOCK_BREAK",
    Custom => "CUSTOM",
    ExpBottle => "EXP_BOTTLE",
    Grindstone => "GRINDSTONE",
    Unknown => "UNKNOWN",
} }

java_enum! { FishHookHookState {
    Unhooked => "UNHOOKED",
    HookedEntity => "HOOKED_ENTITY",
    Bobbing => "BOBBING",
} }

java_enum! { FoxType {
    Red => "RED",
    Snow => "SNOW",
} }

registry_type! { FrogVariant {
    COLD => "cold",
    TEMPERATE => "temperate",
    WARM => "warm",
} }

java_enum! { HorseVariant {
    Horse => "HORSE",
    Donkey => "DONKEY",
    Mule => "MULE",
    UndeadHorse => "UNDEAD_HORSE",
    SkeletonHorse => "SKELETON_HORSE",
    Llama => "LLAMA",
    Camel => "CAMEL",
} }

java_enum! { HorseColor {
    White => "WHITE",
    Creamy => "CREAMY",
    Chestnut => "CHESTNUT",
    Brown => "BROWN",
    Black => "BLACK",
    Gray => "GRAY",
    DarkBrown => "DARK_BROWN",
} }

java_enum! { HorseStyle {
    None => "NONE",
    White => "WHITE",
    Whitefield => "WHITEFIELD",
    WhiteDots => "WHITE_DOTS",
    BlackDots => "BLACK_DOTS",
} }

java_enum! { ItemDisplayItemDisplayTransform {
    None => "NONE",
    ThirdpersonLefthand => "THIRDPERSON_LEFTHAND",
    ThirdpersonRighthand => "THIRDPERSON_RIGHTHAND",
    FirstpersonLefthand => "FIRSTPERSON_LEFTHAND",
    FirstpersonRighthand => "FIRSTPERSON_RIGHTHAND",
    Head => "HEAD",
    Gui => "GUI",
    Ground => "GROUND",
    Fixed => "FIXED",
} }

java_enum! { LlamaColor {
    Creamy => "CREAMY",
    White => "WHITE",
    Brown => "BROWN",
    Gray => "GRAY",
} }

java_enum! { MushroomCowVariant {
    Red => "RED",
    Brown => "BROWN",
} }

java_enum! { OcelotType {
    WildOcelot => "WILD_OCELOT",
    BlackCat => "BLACK_CAT",
    RedCat => "RED_CAT",
    SiameseCat => "SIAMESE_CAT",
} }

java_enum! { PandaGene {
    Normal => "NORMAL",
    Lazy => "LAZY",
    Worried => "WORRIED",
    Playful => "PLAYFUL",
    Brown => "BROWN",
    Weak => "WEAK",
    Aggressive => "AGGRESSIVE",
} }

java_enum! { ParrotVariant {
    Red => "RED",
    Blue => "BLUE",
    Green => "GREEN",
    Cyan => "CYAN",
    Gray => "GRAY",
} }

registry_type! { PigVariant {
    COLD => "cold",
    TEMPERATE => "temperate",
    WARM => "warm",
} }

registry_type! { PigSoundVariant {
    BIG => "big",
    CLASSIC => "classic",
    MINI => "mini",
} }

java_enum! { Pose {
    Standing => "STANDING",
    FallFlying => "FALL_FLYING",
    Sleeping => "SLEEPING",
    Swimming => "SWIMMING",
    SpinAttack => "SPIN_ATTACK",
    Sneaking => "SNEAKING",
    LongJumping => "LONG_JUMPING",
    Dying => "DYING",
    Croaking => "CROAKING",
    UsingTongue => "USING_TONGUE",
    Sitting => "SITTING",
    Roaring => "ROARING",
    Sniffing => "SNIFFING",
    Emerging => "EMERGING",
    Digging => "DIGGING",
    Sliding => "SLIDING",
    Shooting => "SHOOTING",
    Inhaling => "INHALING",
} }

java_enum! { RabbitType {
    Brown => "BROWN",
    White => "WHITE",
    Black => "BLACK",
    BlackAndWhite => "BLACK_AND_WHITE",
    Gold => "GOLD",
    SaltAndPepper => "SALT_AND_PEPPER",
    TheKillerBunny => "THE_KILLER_BUNNY",
} }

java_enum! { SalmonVariant {
    Small => "SMALL",
    Medium => "MEDIUM",
    Large => "LARGE",
} }

java_enum! { SkeletonSkeletonType {
    Normal => "NORMAL",
    Wither => "WITHER",
    Stray => "STRAY",
    Bogged => "BOGGED",
    Parched => "PARCHED",
} }

java_enum! { SnifferState {
    Idling => "IDLING",
    FeelingHappy => "FEELING_HAPPY",
    Scenting => "SCENTING",
    Sniffing => "SNIFFING",
    Searching => "SEARCHING",
    Digging => "DIGGING",
    Rising => "RISING",
} }

java_enum! { SpawnCategory {
    Monster => "MONSTER",
    Animal => "ANIMAL",
    WaterAnimal => "WATER_ANIMAL",
    WaterAmbient => "WATER_AMBIENT",
    WaterUndergroundCreature => "WATER_UNDERGROUND_CREATURE",
    Ambient => "AMBIENT",
    Axolotl => "AXOLOTL",
    Misc => "MISC",
} }

java_enum! { SpellcasterSpell {
    None => "NONE",
    SummonVex => "SUMMON_VEX",
    Fangs => "FANGS",
    Wololo => "WOLOLO",
    Disappear => "DISAPPEAR",
    Blindness => "BLINDNESS",
} }

registry_type! { SulfurCubeArchetype {
    BOUNCY => "bouncy",
    EXPLOSIVE => "explosive",
    FAST_FLAT => "fast_flat",
    FAST_SLIDING => "fast_sliding",
    HIGH_RESISTANCE => "high_resistance",
    HOT => "hot",
    LIGHT => "light",
    REGULAR => "regular",
    SLOW_BOUNCY => "slow_bouncy",
    SLOW_FLAT => "slow_flat",
    SLOW_SLIDING => "slow_sliding",
    STICKY => "sticky",
} }

java_enum! { TextDisplayTextAlignment {
    Center => "CENTER",
    Left => "LEFT",
    Right => "RIGHT",
} }

java_enum! { TropicalFishPattern {
    Kob => "KOB",
    Sunstreak => "SUNSTREAK",
    Snooper => "SNOOPER",
    Dasher => "DASHER",
    Brinely => "BRINELY",
    Spotty => "SPOTTY",
    Flopper => "FLOPPER",
    Stripey => "STRIPEY",
    Glitter => "GLITTER",
    Blockfish => "BLOCKFISH",
    Betty => "BETTY",
    Clayfish => "CLAYFISH",
} }

registry_type! { VillagerType {
    DESERT => "desert",
    JUNGLE => "jungle",
    PLAINS => "plains",
    SAVANNA => "savanna",
    SNOW => "snow",
    SWAMP => "swamp",
    TAIGA => "taiga",
} }

registry_type! { VillagerProfession {
    ARMORER => "armorer",
    BUTCHER => "butcher",
    CARTOGRAPHER => "cartographer",
    CLERIC => "cleric",
    FARMER => "farmer",
    FISHERMAN => "fisherman",
    FLETCHER => "fletcher",
    LEATHERWORKER => "leatherworker",
    LIBRARIAN => "librarian",
    MASON => "mason",
    NITWIT => "nitwit",
    NONE => "none",
    SHEPHERD => "shepherd",
    TOOLSMITH => "toolsmith",
    WEAPONSMITH => "weaponsmith",
} }

java_enum! { WardenAngerLevel {
    Calm => "CALM",
    Agitated => "AGITATED",
    Angry => "ANGRY",
} }

java_enum! { WitherHead {
    Center => "CENTER",
    Left => "LEFT",
    Right => "RIGHT",
} }

registry_type! { WolfVariant {
    ASHEN => "ashen",
    BLACK => "black",
    CHESTNUT => "chestnut",
    PALE => "pale",
    RUSTY => "rusty",
    SNOWY => "snowy",
    SPOTTED => "spotted",
    STRIPED => "striped",
    WOODS => "woods",
} }

registry_type! { WolfSoundVariant {
    ANGRY => "angry",
    BIG => "big",
    CLASSIC => "classic",
    CUTE => "cute",
    GRUMPY => "grumpy",
    PUGLIN => "puglin",
    SAD => "sad",
} }

registry_type! { ZombieNautilusVariant {
    TEMPERATE => "temperate",
    WARM => "warm",
} }

java_enum! { WeatheringCopperState {
    Unaffected => "UNAFFECTED",
    Exposed => "EXPOSED",
    Weathered => "WEATHERED",
    Oxidized => "OXIDIZED",
} }
