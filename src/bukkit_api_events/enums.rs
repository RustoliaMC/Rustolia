java_enum!(BlockFace {
    North => "NORTH",
    East => "EAST",
    South => "SOUTH",
    West => "WEST",
    Up => "UP",
    Down => "DOWN",
    NorthEast => "NORTH_EAST",
    NorthWest => "NORTH_WEST",
    SouthEast => "SOUTH_EAST",
    SouthWest => "SOUTH_WEST",
    WestNorthWest => "WEST_NORTH_WEST",
    NorthNorthWest => "NORTH_NORTH_WEST",
    NorthNorthEast => "NORTH_NORTH_EAST",
    EastNorthEast => "EAST_NORTH_EAST",
    EastSouthEast => "EAST_SOUTH_EAST",
    SouthSouthEast => "SOUTH_SOUTH_EAST",
    SouthSouthWest => "SOUTH_SOUTH_WEST",
    WestSouthWest => "WEST_SOUTH_WEST",
    Same => "SELF",
});

java_enum!(DyeColor {
    White => "WHITE",
    Orange => "ORANGE",
    Magenta => "MAGENTA",
    LightBlue => "LIGHT_BLUE",
    Yellow => "YELLOW",
    Lime => "LIME",
    Pink => "PINK",
    Gray => "GRAY",
    LightGray => "LIGHT_GRAY",
    Cyan => "CYAN",
    Purple => "PURPLE",
    Blue => "BLUE",
    Brown => "BROWN",
    Green => "GREEN",
    Red => "RED",
    Black => "BLACK",
});

java_enum!(DragonPhase {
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
});

java_enum!(EquipmentSlot {
    Hand => "HAND",
    OffHand => "OFF_HAND",
    Feet => "FEET",
    Legs => "LEGS",
    Chest => "CHEST",
    Head => "HEAD",
    Body => "BODY",
    Saddle => "SADDLE",
});

java_enum!(MainHand {
    Left => "LEFT",
    Right => "RIGHT",
});

java_enum!(PortalType {
    Nether => "NETHER",
    Ender => "ENDER",
    EndGateway => "END_GATEWAY",
    Custom => "CUSTOM",
});

java_enum!(Pose {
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
});

java_enum!(SignSide {
    Front => "FRONT",
    Back => "BACK",
});

java_enum!(SoundCategory {
    Master => "MASTER",
    Music => "MUSIC",
    Records => "RECORDS",
    Weather => "WEATHER",
    Blocks => "BLOCKS",
    Hostile => "HOSTILE",
    Neutral => "NEUTRAL",
    Players => "PLAYERS",
    Ambient => "AMBIENT",
    Voice => "VOICE",
    Ui => "UI",
});

java_enum!(RelativeTeleportFlag {
    VelocityX => "VELOCITY_X",
    VelocityY => "VELOCITY_Y",
    VelocityZ => "VELOCITY_Z",
    VelocityRotation => "VELOCITY_ROTATION",
});

impl BlockFace {
    pub const fn offset(self) -> [i32; 3] {
        match self {
            Self::North => [0, 0, -1],
            Self::East => [1, 0, 0],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::Up => [0, 1, 0],
            Self::Down => [0, -1, 0],
            Self::NorthEast => [1, 0, -1],
            Self::NorthWest => [-1, 0, -1],
            Self::SouthEast => [1, 0, 1],
            Self::SouthWest => [-1, 0, 1],
            Self::WestNorthWest => [-2, 0, -1],
            Self::NorthNorthWest => [-1, 0, -2],
            Self::NorthNorthEast => [1, 0, -2],
            Self::EastNorthEast => [2, 0, -1],
            Self::EastSouthEast => [2, 0, 1],
            Self::SouthSouthEast => [1, 0, 2],
            Self::SouthSouthWest => [-1, 0, 2],
            Self::WestSouthWest => [-2, 0, 1],
            Self::Same => [0, 0, 0],
        }
    }
}
