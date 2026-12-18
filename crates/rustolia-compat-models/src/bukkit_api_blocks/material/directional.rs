use super::*;
use BlockFace::*;

const NESW: &[BlockFace] = &[North, East, South, West];
const SWNE: &[BlockFace] = &[South, West, North, East];
const SIX: &[BlockFace] = &[Down, Up, North, South, West, East];
const BUTTON: &[BlockFace] = &[Down, East, West, South, North, Up];
const OBSERVER: &[BlockFace] = &[Down, Up, South, North, East, West];
const ROTATION: &[BlockFace] = &[
    South,
    SouthSouthWest,
    SouthWest,
    WestSouthWest,
    West,
    WestNorthWest,
    NorthWest,
    NorthNorthWest,
    North,
    NorthNorthEast,
    NorthEast,
    EastNorthEast,
    East,
    EastSouthEast,
    SouthEast,
    SouthSouthEast,
];

fn decode(table: &[BlockFace], index: u8) -> Option<BlockFace> {
    table.get(index as usize).copied()
}

fn encode(table: &[BlockFace], face: BlockFace, fallback: u8) -> u8 {
    table
        .iter()
        .position(|&value| value == face)
        .map_or(fallback, |index| index as u8)
}

macro_rules! facing {
    ($name:ident, $get:ident, $get_expr:expr, $set:ident, $face:ident, $set_expr:expr) => {
        impl Directional for $name {
            fn facing(&$get) -> Option<BlockFace> { $get_expr }
            fn set_facing_direction(&mut $set, $face: BlockFace) { $set_expr }
        }
    };
}
macro_rules! attach {
    ($name:ident, $this:ident, $expr:expr) => {
        impl Attachable for $name {
            fn attached_face(&$this) -> Option<BlockFace> { $expr }
        }
    };
}
macro_rules! simple_attach {
    ($name:ident, $this:ident, $attached:expr, $setter:ident, $face:ident, $set:expr) => {
        attach!($name, $this, $attached);
        impl SimpleAttachableMaterialData for $name {}
        facing!(
            $name,
            self,
            self.facing_from_attachment(),
            $setter,
            $face,
            $set
        );
    };
}
macro_rules! orientation {
    ($name:ident, $table:expr, $mask:expr, $keep:expr, $get_default:expr, $set_default:expr) => {
        facing!(
            $name,
            self,
            decode($table, self.data() & $mask).or($get_default),
            self,
            face,
            self.set_data((self.data() & $keep) | encode($table, face, $set_default))
        );
    };
}

value!(Bed, LEGACY_BED_BLOCK);
orientation!(Bed, SWNE, 7, 8, Some(East), 3);
impl Bed {
    flag!(is_head_of_bed, set_head_of_bed, 8, !8);
}

value!(Door, LEGACY_WOODEN_DOOR);
orientation!(Door, &[West, North, East, South], 3, 12, None, 0);
openable!(Door);
impl Door {
    flag!(is_top_half, set_top_half, 8, !8);
    flag!(hinge, set_hinge, 1, !1);
    pub const fn hinge_corner(&self) -> BlockFace {
        SelfFace
    }
    pub fn wood_door_of_species(species: TreeSpecies) -> Material {
        match species {
            TreeSpecies::Generic => Material::LEGACY_WOODEN_DOOR,
            TreeSpecies::Redwood => Material::LEGACY_SPRUCE_DOOR,
            TreeSpecies::Birch => Material::LEGACY_BIRCH_DOOR,
            TreeSpecies::Jungle => Material::LEGACY_JUNGLE_DOOR,
            TreeSpecies::Acacia => Material::LEGACY_ACACIA_DOOR,
            TreeSpecies::DarkOak => Material::LEGACY_DARK_OAK_DOOR,
        }
    }
    pub fn bottom(material: Material, face: BlockFace, open: bool) -> Self {
        let mut door = Self::new(material, 0);
        door.set_facing_direction(face);
        door.set_open(open);
        door
    }
    pub fn top(material: Material, hinge_right: bool) -> Self {
        let mut door = Self::new(material, 8);
        door.set_hinge(hinge_right);
        door
    }
}

value!(Gate, LEGACY_FENCE_GATE);
orientation!(Gate, &[East, South, West, North], 3, !3, None, 0);
openable!(Gate);

value!(Stairs);
const STAIRS: &[BlockFace] = &[East, West, South, North];
facing!(
    Stairs,
    self,
    Some(self.descending_direction()),
    self,
    face,
    self.set_data((self.data() & 12) | encode(STAIRS, face, 0))
);
impl Stairs {
    flag!(is_inverted, set_inverted, 4, 3);
    pub fn ascending_direction(&self) -> BlockFace {
        STAIRS[(self.data() & 3) as usize]
    }
    pub fn descending_direction(&self) -> BlockFace {
        self.ascending_direction().opposite()
    }
}

value!(TrapDoor, LEGACY_TRAP_DOOR);
simple_attach!(
    TrapDoor,
    self,
    decode(&[South, North, East, West], self.data() & 3),
    self,
    face,
    self.set_data((self.data() & 12) | encode(&[North, South, West, East], face, 0))
);
openable!(TrapDoor);
impl TrapDoor {
    flag!(is_inverted, set_inverted, 8, 7);
}

value!(CocoaPlant, LEGACY_COCOA);
orientation!(CocoaPlant, SWNE, 3, 12, None, 0);
attach!(CocoaPlant, self, self.facing().map(BlockFace::opposite));
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CocoaPlantSize {
    Small,
    Medium,
    Large,
}
impl CocoaPlant {
    pub fn size(&self) -> CocoaPlantSize {
        match self.data() & 12 {
            0 => CocoaPlantSize::Small,
            4 => CocoaPlantSize::Medium,
            _ => CocoaPlantSize::Large,
        }
    }
    pub fn set_size(&mut self, size: CocoaPlantSize) {
        self.set_data(
            (self.data() & 3)
                | match size {
                    CocoaPlantSize::Small => 0,
                    CocoaPlantSize::Medium => 4,
                    CocoaPlantSize::Large => 8,
                },
        );
    }
}

value!(Comparator, LEGACY_REDSTONE_COMPARATOR_OFF);
orientation!(Comparator, NESW, 3, 12, None, 0);
power!(
    Comparator,
    self,
    *self.item_type() == Material::LEGACY_REDSTONE_COMPARATOR_ON
);
impl Comparator {
    flag!(is_subtraction_mode, set_subtraction_mode, 4, 11);
    pub fn is_being_powered(&self) -> bool {
        self.data() & 8 != 0
    }
    pub fn configured(face: BlockFace, subtraction: bool, powered: bool) -> Self {
        let material = if powered {
            Material::LEGACY_REDSTONE_COMPARATOR_ON
        } else {
            Material::LEGACY_REDSTONE_COMPARATOR_OFF
        };
        let mut value = Self::new(material, 0);
        value.set_facing_direction(face);
        value.set_subtraction_mode(subtraction);
        value
    }
}

value!(Diode, LEGACY_DIODE_BLOCK_ON);
power!(
    Diode,
    self,
    *self.item_type() == Material::LEGACY_DIODE_BLOCK_ON
);
facing!(Diode, self, decode(NESW, self.data() & 3), self, face, {
    let delay = self.delay();
    self.set_data(encode(NESW, face, 0));
    self.set_delay(delay);
});
impl Diode {
    pub fn delay(&self) -> i32 {
        (i32::from(self.data() as i8) >> 2) + 1
    }
    pub fn set_delay(&mut self, delay: i32) {
        self.set_data((self.data() & 3) | (((delay.clamp(1, 4) - 1) as u8) << 2));
    }
    pub fn configured(face: BlockFace, delay: i32, powered: bool) -> Self {
        let material = if powered {
            Material::LEGACY_DIODE_BLOCK_ON
        } else {
            Material::LEGACY_DIODE_BLOCK_OFF
        };
        let mut value = Self::new(material, 0);
        value.set_facing_direction(face);
        value.set_delay(delay);
        value
    }
}

fn wall_facing(data: u8) -> Option<BlockFace> {
    data.checked_sub(2)
        .and_then(|index| decode(&SIX[2..], index))
}
fn set_wall_facing(face: BlockFace) -> u8 {
    2 + encode(&SIX[2..], face, 3)
}

macro_rules! directional_container {
    ($name:ident $(, $default:ident)?) => {
        value!($name $(, $default)?);
        facing!($name, self, wall_facing(self.data()).or(Some(East)), self, face,
            self.set_data(set_wall_facing(face)));
    }
}
directional_container!(DirectionalContainer);
directional_container!(FurnaceAndDispenser);
directional_container!(Chest, LEGACY_CHEST);
directional_container!(EnderChest, LEGACY_ENDER_CHEST);
directional_container!(Furnace, LEGACY_FURNACE);
value!(Dispenser, LEGACY_DISPENSER);
orientation!(Dispenser, SIX, 7, 0, Some(East), 5);

macro_rules! rotating {
    ($name:ident, $default:ident, $wall:ident, $is_wall:ident) => {
        value!($name, $default);
        impl $name {
            pub fn $is_wall(&self) -> bool {
                *self.item_type() == Material::$wall
            }
        }
        attach!(
            $name,
            self,
            if self.$is_wall() {
                wall_facing(self.data()).map(BlockFace::opposite)
            } else {
                Some(Down)
            }
        );
        facing!(
            $name,
            self,
            if self.$is_wall() {
                wall_facing(self.data())
            } else {
                decode(ROTATION, self.data())
            },
            self,
            face,
            self.set_data(if self.$is_wall() {
                set_wall_facing(face)
            } else {
                encode(ROTATION, face, 14)
            })
        );
    };
}
rotating!(Banner, LEGACY_BANNER, LEGACY_WALL_BANNER, is_wall_banner);
rotating!(Sign, LEGACY_SIGN_POST, LEGACY_WALL_SIGN, is_wall_sign);

value!(Hopper, LEGACY_HOPPER);
const HOPPER: &[BlockFace] = &[Down, Down, North, South, West, East];
orientation!(Hopper, HOPPER, 7, 8, Some(Down), 0);
power!(Hopper, self, !self.is_active());
impl Hopper {
    pub fn is_active(&self) -> bool {
        self.data() & 8 == 0
    }
    pub fn set_active(&mut self, active: bool) {
        self.set_data((self.data() & 7) | if active { 0 } else { 8 });
    }
    pub fn configured(face: BlockFace, active: bool) -> Self {
        let mut hopper = Self::default();
        hopper.set_facing_direction(face);
        hopper.set_active(active);
        hopper
    }
}

value!(Ladder, LEGACY_LADDER);
simple_attach!(
    Ladder,
    self,
    wall_facing(self.data()).map(BlockFace::opposite),
    self,
    face,
    self.set_data(match face {
        South => 2,
        North => 3,
        East => 4,
        West => 5,
        _ => 0,
    })
);

value!(Button, LEGACY_STONE_BUTTON);
simple_attach!(
    Button,
    self,
    decode(BUTTON, self.data() & 7).map(BlockFace::opposite),
    self,
    face,
    self.set_data((self.data() & 8) | encode(BUTTON, face, 0))
);
impl Button {
    flag!(powered, set_powered, 8, !8);
}
power!(Button, self, self.powered());

value!(Lever, LEGACY_LEVER);
simple_attach!(
    Lever,
    self,
    decode(
        &[Up, West, East, North, South, Down, Down, Up],
        self.data() & 7
    ),
    self,
    face,
    {
        let index = match (self.attached_face(), face) {
            (Some(Down), North | South) => 5,
            (Some(Down), East | West) => 6,
            (Some(Up), North | South) => 7,
            (Some(Up | Down), _) => 0,
            (_, East | West | North | South) => encode(BUTTON, face, 0),
            _ => 0,
        };
        self.set_data((self.data() & 8) | index);
    }
);
impl Lever {
    flag!(powered, set_powered, 8, !8);
}
power!(Lever, self, self.powered());

value!(Observer, LEGACY_OBSERVER);
orientation!(Observer, OBSERVER, 7, 8, None, 0);
power!(Observer, self, self.data() & 8 != 0);

value!(PistonBaseMaterial);
value!(PistonExtensionMaterial);
orientation!(PistonBaseMaterial, SIX, 7, 8, Some(SelfFace), 0);
orientation!(PistonExtensionMaterial, SIX, 7, 8, Some(SelfFace), 0);
attach!(
    PistonExtensionMaterial,
    self,
    self.facing().map(BlockFace::opposite)
);
power!(PistonBaseMaterial, self, self.powered());
impl PistonBaseMaterial {
    flag!(powered, set_powered, 8, !8);
    pub fn is_sticky(&self) -> bool {
        *self.item_type() == Material::LEGACY_PISTON_STICKY_BASE
    }
}
impl PistonExtensionMaterial {
    flag!(is_sticky, set_sticky, 8, !8);
}

value!(Pumpkin, LEGACY_PUMPKIN);
facing!(
    Pumpkin,
    self,
    decode(&[North, East, South], self.data()).or(Some(East)),
    self,
    face,
    self.set_data(encode(NESW, face, 3))
);
impl Pumpkin {
    pub fn is_lit(&self) -> bool {
        *self.item_type() == Material::LEGACY_JACK_O_LANTERN
    }
}

value!(Skull, LEGACY_SKULL);
facing!(
    Skull,
    self,
    wall_facing(self.data()).or(Some(SelfFace)),
    self,
    face,
    self.set_data(match face {
        North | South | West | East => set_wall_facing(face),
        _ => 1,
    })
);
// The skull setter uses byte 1 for the standing skull (byte 0 also decodes to SELF).

macro_rules! torch {
    ($name:ident, $default:ident) => {
        value!($name, $default);
        simple_attach!(
            $name,
            self,
            match self.data() {
                1 => Some(West),
                2 => Some(East),
                3 => Some(North),
                4 => Some(South),
                _ => Some(Down),
            },
            self,
            face,
            self.set_data(match face {
                East => 1,
                West => 2,
                South => 3,
                North => 4,
                _ => 5,
            })
        );
    };
}
torch!(Torch, LEGACY_TORCH);
torch!(RedstoneTorch, LEGACY_REDSTONE_TORCH_ON);
power!(
    RedstoneTorch,
    self,
    *self.item_type() == Material::LEGACY_REDSTONE_TORCH_ON
);

value!(TripwireHook, LEGACY_TRIPWIRE_HOOK);
simple_attach!(
    TripwireHook,
    self,
    decode(NESW, self.data() & 3),
    self,
    face,
    self.set_data((self.data() & 12) | encode(SWNE, face, 0))
);
impl TripwireHook {
    flag!(is_connected, set_connected, 4, 11);
    flag!(is_activated, set_activated, 8, 7);
}
power!(TripwireHook, self, self.is_activated());
