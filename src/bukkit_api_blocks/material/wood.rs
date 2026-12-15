use super::*;
use BlockFace::*;

value!(Wood, LEGACY_WOOD);
value!(Tree, LEGACY_LOG);
value!(Leaves, LEGACY_LEAVES);
value!(Sapling, LEGACY_SAPLING);
value!(WoodenStep, LEGACY_WOOD_STEP);

fn species_material(material: Material, species: TreeSpecies) -> Material {
    match (material.name(), species.data() >= 4) {
        ("LEGACY_LOG_2", false) => Material::LEGACY_LOG,
        ("LEGACY_LEAVES_2", false) => Material::LEGACY_LEAVES,
        ("LEGACY_LOG", true) => Material::LEGACY_LOG_2,
        ("LEGACY_LEAVES", true) => Material::LEGACY_LEAVES_2,
        _ => material,
    }
}

macro_rules! species {
    ($($name:ident),+ $(,)?) => {$(
        impl $name {
            pub fn with_species(material: Material, species: TreeSpecies) -> Result<Self, MaterialError> {
                let mut value = Self::new(species_material(material, species), 0);
                value.set_species(species)?;
                Ok(value)
            }

            pub fn species(&self) -> Result<Option<TreeSpecies>, MaterialError> {
                let data = match self.item_type().name() {
                    "LEGACY_WOOD" | "LEGACY_WOOD_DOUBLE_STEP" => self.data(),
                    "LEGACY_LOG" | "LEGACY_LEAVES" => self.data() & 3,
                    "LEGACY_LOG_2" | "LEGACY_LEAVES_2" => (self.data() & 3) | 4,
                    "LEGACY_SAPLING" | "LEGACY_WOOD_STEP" => self.data() & 7,
                    _ => return Err(MaterialError::UnsupportedMaterial),
                };
                Ok(TreeSpecies::from_data(data))
            }

            pub fn set_species(&mut self, species: TreeSpecies) -> Result<(), MaterialError> {
                let index = species.data();
                let data = match self.item_type().name() {
                    "LEGACY_WOOD" | "LEGACY_WOOD_DOUBLE_STEP" => index,
                    "LEGACY_LOG" | "LEGACY_LEAVES" if index < 4 => (self.data() & 12) | index,
                    "LEGACY_LOG_2" | "LEGACY_LEAVES_2" if index >= 4 => (self.data() & 12) | (index & 3),
                    "LEGACY_LOG" | "LEGACY_LOG_2" | "LEGACY_LEAVES" | "LEGACY_LEAVES_2" =>
                        return Err(MaterialError::IncompatibleSpecies(species)),
                    "LEGACY_SAPLING" | "LEGACY_WOOD_STEP" => (self.data() & 8) | index,
                    _ => return Err(MaterialError::UnsupportedMaterial),
                };
                self.set_data(data);
                Ok(())
            }
        }
    )+};
}
species!(Wood, Tree, Leaves, Sapling, WoodenStep);

impl Tree {
    pub fn direction(&self) -> BlockFace {
        match self.data() & 12 {
            4 => West,
            8 => North,
            12 => SelfFace,
            _ => Up,
        }
    }
    pub fn set_direction(&mut self, face: BlockFace) {
        let axis = match face {
            West | East => 4,
            North | South => 8,
            SelfFace => 12,
            _ => 0,
        };
        self.set_data((self.data() & 3) | axis);
    }
}

impl Leaves {
    pub fn is_decaying(&self) -> bool {
        self.data() & 8 != 0
    }
    pub fn set_decaying(&mut self, decaying: bool) {
        self.set_data((self.data() & 3) | if decaying { 8 } else { self.data() & 4 });
    }
    pub fn is_decayable(&self) -> bool {
        self.data() & 4 == 0
    }
    pub fn set_decayable(&mut self, decayable: bool) {
        self.set_data((self.data() & 3) | if decayable { self.data() & 8 } else { 4 });
    }
}

impl Sapling {
    flag!(is_instant_growable, set_instant_growable, 8, 7);
}
impl WoodenStep {
    flag!(is_inverted, set_inverted, 8, 7);
}
