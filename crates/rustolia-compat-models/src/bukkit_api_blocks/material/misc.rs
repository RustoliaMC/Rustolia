use std::collections::BTreeSet;

use super::types::MushroomBlockTexture;
use super::*;
use BlockFace::*;

value!(Cake, LEGACY_CAKE_BLOCK);
impl Cake {
    pub fn slices_eaten(&self) -> i32 {
        i32::from(self.data() as i8)
    }
    pub fn slices_remaining(&self) -> i32 {
        6 - self.slices_eaten()
    }
    pub fn set_slices_eaten(&mut self, eaten: i32) {
        if eaten < 6 {
            self.set_data(eaten as u8);
        }
    }
    pub fn set_slices_remaining(&mut self, remaining: i32) {
        self.set_data(6_i32.wrapping_sub(remaining.min(6)) as u8);
    }
}

value!(Cauldron, LEGACY_CAULDRON);
impl Cauldron {
    pub fn is_full(&self) -> bool {
        self.data() as i8 >= 3
    }
    pub fn is_empty(&self) -> bool {
        self.data() as i8 <= 0
    }
}

macro_rules! data_value {
    ($name:ident, $default:ident, $kind:ident, $getter:ident, $setter:ident) => {
        value!($name, $default);
        impl $name {
            pub fn $getter(&self) -> Option<$kind> {
                $kind::from_data(self.data())
            }
            pub fn $setter(&mut self, value: $kind) {
                self.set_data(value.data());
            }
        }
    };
}
data_value!(Coal, LEGACY_COAL, CoalType, coal_type, set_coal_type);
data_value!(
    LongGrass,
    LEGACY_LONG_GRASS,
    GrassSpecies,
    species,
    set_species
);
data_value!(
    Sandstone,
    LEGACY_SANDSTONE,
    SandstoneType,
    sandstone_type,
    set_sandstone_type
);

value!(Command, LEGACY_COMMAND);
impl Command {
    flag!(powered, set_powered, 1, !1);
}
power!(Command, self, self.powered());

value!(Crops, LEGACY_CROPS);
impl Crops {
    pub fn state(&self) -> Result<CropState, MaterialError> {
        let index = match self.item_type().name() {
            "LEGACY_CROPS" | "LEGACY_CARROT" | "LEGACY_POTATO" => self.data() & 7,
            "LEGACY_BEETROOT_BLOCK" | "LEGACY_NETHER_WARTS" => ((self.data() & 3) * 7).div_ceil(3),
            _ => return Err(MaterialError::UnsupportedMaterial),
        };
        Ok(CropState::ALL[index as usize])
    }
    pub fn set_state(&mut self, state: CropState) -> Result<(), MaterialError> {
        self.set_data(match self.item_type().name() {
            "LEGACY_CROPS" | "LEGACY_CARROT" | "LEGACY_POTATO" => (self.data() & 8) | state.data(),
            "LEGACY_BEETROOT_BLOCK" | "LEGACY_NETHER_WARTS" => {
                (self.data() & 12) | (state.data() >> 1)
            }
            _ => return Err(MaterialError::UnsupportedMaterial),
        });
        Ok(())
    }
}

value!(Dye, LEGACY_INK_SACK);
impl Colorable for Dye {
    fn color(&self) -> Option<DyeColor> {
        DyeColor::from_dye_data(self.data())
    }
    fn set_color(&mut self, color: DyeColor) {
        self.set_data(color.dye_data());
    }
}
value!(Wool, LEGACY_WOOL);
impl Colorable for Wool {
    fn color(&self) -> Option<DyeColor> {
        DyeColor::from_data(self.data())
    }
    fn set_color(&mut self, color: DyeColor) {
        self.set_data(color.data());
    }
}

value!(FlowerPot, LEGACY_FLOWER_POT);
impl FlowerPot {
    pub fn contents(&self) -> Option<MaterialData> {
        let (material, data) = match self.data() {
            1 => (Material::LEGACY_RED_ROSE, 0),
            2 => (Material::LEGACY_YELLOW_FLOWER, 0),
            n @ 3..=6 => (Material::LEGACY_LOG, n - 3),
            7 => (Material::LEGACY_RED_MUSHROOM, 0),
            8 => (Material::LEGACY_BROWN_MUSHROOM, 0),
            9 => (Material::LEGACY_CACTUS, 0),
            10 => (Material::LEGACY_DEAD_BUSH, 0),
            11 => (Material::LEGACY_LONG_GRASS, GrassSpecies::FernLike.data()),
            _ => return None,
        };
        Some(MaterialData::new(material, data))
    }
    pub fn set_contents(&mut self, contents: &MaterialData) {
        let code = match contents.item_type().name() {
            "LEGACY_RED_ROSE" => 1,
            "LEGACY_YELLOW_FLOWER" => 2,
            "LEGACY_SAPLING" => match TreeSpecies::from_data(contents.data() & 7) {
                Some(TreeSpecies::Generic) => 3,
                Some(TreeSpecies::Redwood) => 4,
                Some(TreeSpecies::Birch) => 5,
                _ => 6,
            },
            "LEGACY_RED_MUSHROOM" => 7,
            "LEGACY_BROWN_MUSHROOM" => 8,
            "LEGACY_CACTUS" => 9,
            "LEGACY_DEAD_BUSH" => 10,
            "LEGACY_LONG_GRASS" if contents.data() == GrassSpecies::FernLike.data() => 11,
            _ => return,
        };
        self.set_data(code);
    }
}

value!(Mushroom);
impl Mushroom {
    pub fn with_texture(
        material: Material,
        texture: MushroomBlockTexture,
    ) -> Result<Self, MaterialError> {
        if !matches!(
            material.name(),
            "LEGACY_HUGE_MUSHROOM_1" | "LEGACY_HUGE_MUSHROOM_2"
        ) {
            return Err(MaterialError::UnsupportedMaterial);
        }
        Ok(Self::new(material, texture.data()))
    }

    pub fn is_stem(&self) -> bool {
        matches!(self.data(), 10 | 15)
    }
    pub fn set_stem(&mut self) {
        self.set_block_texture(MushroomBlockTexture::StemSides);
    }
    pub fn block_texture(&self) -> Option<MushroomBlockTexture> {
        MushroomBlockTexture::from_data(self.data())
    }
    pub fn set_block_texture(&mut self, texture: MushroomBlockTexture) {
        self.set_data(texture.data());
    }
    pub fn is_face_painted(&self, face: BlockFace) -> bool {
        let data = self.data() as i8;
        if data == 0 || self.is_stem() {
            return false;
        }
        match face {
            West => data < 4,
            East => data > 6,
            North => data % 3 == 0,
            South => data % 3 == 1,
            Up => true,
            Down | SelfFace => data == 14,
            _ => false,
        }
    }
    pub fn set_face_painted(
        &mut self,
        mut face: BlockFace,
        mut painted: bool,
    ) -> Result<(), MaterialError> {
        if painted == self.is_face_painted(face) {
            return Ok(());
        }
        let mut data = self.data();
        if data == 0 || self.is_stem() {
            data = 5;
        }
        if data == 14 && !painted {
            data = 5;
            face = face.opposite();
            painted = true;
        }
        let sign = if painted { 1 } else { -1 };
        self.set_data(match face {
            West => data.wrapping_add_signed(-3 * sign),
            East => data.wrapping_add_signed(3 * sign),
            North => data.wrapping_add_signed(sign),
            South => data.wrapping_add_signed(-sign),
            Up if painted => data,
            Up => 0,
            SelfFace | Down if painted => 14,
            SelfFace | Down => 0,
            _ => return Err(MaterialError::UnsupportedFace(face)),
        });
        Ok(())
    }
    pub fn painted_faces(&self) -> BTreeSet<BlockFace> {
        BlockFace::ALL
            .into_iter()
            .filter(|face| face.is_cartesian() && self.is_face_painted(*face))
            .collect()
    }
}

value!(NetherWarts, LEGACY_NETHER_WARTS);
impl NetherWarts {
    pub fn state(&self) -> NetherWartsState {
        NetherWartsState::from_data(self.data()).unwrap_or(NetherWartsState::Ripe)
    }
    pub fn set_state(&mut self, state: NetherWartsState) {
        self.set_data(state.data());
    }
}

value!(PressurePlate, LEGACY_WOOD_PLATE);
impl PressureSensor for PressurePlate {
    fn is_pressed(&self) -> bool {
        self.data() == 1
    }
}
value!(RedstoneWire, LEGACY_REDSTONE_WIRE);
power!(RedstoneWire, self, self.data() as i8 > 0);

value!(SpawnEgg, LEGACY_MONSTER_EGG);
impl SpawnEgg {
    pub fn spawned_type(&self) -> Option<LegacyEntityType> {
        // Bukkit sign-extends the byte and its entity registry has only positive IDs.
        let id = u8::try_from(self.data() as i8).ok()?;
        LegacyEntityType::from_id(id)
    }
    pub fn set_spawned_type(&mut self, entity: LegacyEntityType) {
        self.set_data(entity.id());
    }
}

value!(Tripwire, LEGACY_TRIPWIRE);
impl Tripwire {
    flag!(is_activated, set_activated, 4, 11);
    flag!(is_object_triggering, set_object_triggering, 1, 14);
}

value!(Vine, LEGACY_VINE);
impl Vine {
    fn face_bits(face: BlockFace) -> Option<u8> {
        Some(match face {
            South => 1,
            West => 2,
            North => 4,
            East => 8,
            SouthWest => 3,
            SouthEast => 9,
            NorthWest => 6,
            NorthEast => 12,
            Up => 0,
            _ => return None,
        })
    }
    pub fn from_faces(faces: impl IntoIterator<Item = BlockFace>) -> Self {
        let mut vine = Self::default();
        for face in faces {
            if let South | West | North | East = face {
                let _ = vine.put_on_face(face);
            }
        }
        vine
    }
    pub fn is_on_face(&self, face: BlockFace) -> bool {
        Self::face_bits(face).is_some_and(|bits| self.data() & bits == bits)
    }
    pub fn put_on_face(&mut self, face: BlockFace) -> Result<(), MaterialError> {
        let bits = Self::face_bits(face).ok_or(MaterialError::UnsupportedFace(face))?;
        self.set_data(self.data() | bits);
        Ok(())
    }
    pub fn remove_from_face(&mut self, face: BlockFace) -> Result<(), MaterialError> {
        let bits = Self::face_bits(face).ok_or(MaterialError::UnsupportedFace(face))?;
        self.set_data(self.data() & !bits);
        Ok(())
    }
}

macro_rules! textured {
    ($name:ident, $default:ident, $read:expr, $keep:expr, $($tex:ident),+) => {
        value!($name, $default);
        impl $name {
            pub const TEXTURES: &'static [Material] = &[$(Material::$tex),+];
            pub fn from_material(material: Material) -> Self {
                let (material, index) = match Self::TEXTURES.iter().position(|texture| *texture == material) {
                    Some(index) => (Material::$default, index as u8),
                    None => (material, 0),
                };
                Self::new(material, index)
            }
        }
        impl TexturedMaterial for $name {
            fn textures(&self) -> &'static [Material] { Self::TEXTURES }
            fn material(&self) -> Option<&'static Material> {
                let index = (self.data() & $read) as i8;
                if index < 0 { return None; }
                Some(Self::TEXTURES.get(index as usize).unwrap_or(&Self::TEXTURES[0]))
            }
            fn set_material(&mut self, material: &Material) {
                let index = Self::TEXTURES.iter().position(|texture| texture == material).unwrap_or(0);
                self.set_data((self.data() & $keep) | index as u8);
            }
        }
    };
}
textured!(
    MonsterEggs,
    LEGACY_MONSTER_EGGS,
    255,
    0,
    LEGACY_STONE,
    LEGACY_COBBLESTONE,
    LEGACY_SMOOTH_BRICK
);
textured!(
    SmoothBrick,
    LEGACY_SMOOTH_BRICK,
    255,
    0,
    LEGACY_STONE,
    LEGACY_MOSSY_COBBLESTONE,
    LEGACY_COBBLESTONE,
    LEGACY_SMOOTH_BRICK
);
textured!(
    Step,
    LEGACY_STEP,
    7,
    8,
    LEGACY_STONE,
    LEGACY_SANDSTONE,
    LEGACY_WOOD,
    LEGACY_COBBLESTONE,
    LEGACY_BRICK,
    LEGACY_SMOOTH_BRICK,
    LEGACY_NETHER_BRICK,
    LEGACY_QUARTZ_BLOCK
);
impl Step {
    flag!(is_inverted, set_inverted, 8, 7);
}
