use super::super::{BlockState, Key};

pub type BlockSection = Box<[BlockState; 4096]>;
pub type BiomeSection = Box<[Key; 64]>;
pub type LightSection = Box<[u8; 2048]>;

#[derive(Clone, Debug)]
pub struct ChunkSection {
    pub blocks: BlockSection,
    pub biomes: Option<BiomeSection>,
    pub sky_light: Option<LightSection>,
    pub emitted_light: Option<LightSection>,
    pub empty: bool,
}

#[derive(Clone, Debug)]
pub struct SnapshotWorld {
    pub name: String,
    pub key: Key,
    pub min_height: i32,
    pub max_height: i32,
    pub sea_level: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotOptions {
    pub include_heightmap: bool,
    pub include_biomes: bool,
    pub include_biome_temperature: bool,
    pub include_light: bool,
}

#[derive(Clone, Debug)]
pub struct CraftChunkSnapshot {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub world: SnapshotWorld,
    pub capture_full_time: i64,
    sections: Vec<ChunkSection>,
    highest_taken: Option<Box<[i32; 256]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    Coordinates,
    Section,
    MissingBiome,
    MissingLight,
    MissingHeightMap,
}

impl CraftChunkSnapshot {
    pub fn new(
        chunk_x: i32,
        chunk_z: i32,
        world: SnapshotWorld,
        capture_full_time: i64,
        sections: Vec<ChunkSection>,
        highest_taken: Option<Box<[i32; 256]>>,
    ) -> Self {
        Self {
            chunk_x,
            chunk_z,
            world,
            capture_full_time,
            sections,
            highest_taken,
        }
    }

    /// Copy the captured sections, applying CraftChunk's defaults for missing light layers.
    pub fn capture(
        chunk: [i32; 2],
        world: SnapshotWorld,
        capture_full_time: i64,
        source: &[ChunkSection],
        first_available: Option<&[i32; 256]>,
        has_sky_light: bool,
        options: SnapshotOptions,
    ) -> Self {
        let sections = source
            .iter()
            .map(|input| ChunkSection {
                blocks: input.blocks.clone(),
                empty: input.empty,
                biomes: if options.include_biomes || options.include_biome_temperature {
                    input.biomes.clone()
                } else {
                    None
                },
                sky_light: options.include_light.then(|| {
                    input
                        .sky_light
                        .clone()
                        .unwrap_or_else(|| Box::new([if has_sky_light { 255 } else { 0 }; 2048]))
                }),
                emitted_light: options.include_light.then(|| {
                    input
                        .emitted_light
                        .clone()
                        .unwrap_or_else(|| Box::new([0; 2048]))
                }),
            })
            .collect();
        let heights = first_available
            .filter(|_| options.include_heightmap)
            .map(|heights| Box::new(heights.map(|height| height.wrapping_sub(1))));
        Self::new(
            chunk[0],
            chunk[1],
            world,
            capture_full_time,
            sections,
            heights,
        )
    }

    fn column(&self, x: i32, y: i32, z: i32) -> Result<usize, SnapshotError> {
        if !(0..16).contains(&x)
            || !(0..16).contains(&z)
            || !(self.world.min_height..=self.world.max_height).contains(&y)
        {
            return Err(SnapshotError::Coordinates);
        }
        Ok((z * 16 + x) as usize)
    }
    fn section(&self, x: i32, y: i32, z: i32) -> Result<&ChunkSection, SnapshotError> {
        self.column(x, y, z)?;
        let index = (i64::from(y) - i64::from(self.world.min_height)) >> 4;
        self.sections
            .get(index as usize)
            .ok_or(SnapshotError::Section)
    }
    pub fn block_data(&self, x: i32, y: i32, z: i32) -> Result<&BlockState, SnapshotError> {
        let section = self.section(x, y, z)?;
        Ok(&section.blocks[(((y & 15) << 8) | (z << 4) | x) as usize])
    }
    pub fn block_type(&self, x: i32, y: i32, z: i32) -> Result<&Key, SnapshotError> {
        Ok(&self.block_data(x, y, z)?.material)
    }
    pub fn legacy_data(&self, x: i32, y: i32, z: i32) -> Result<u8, SnapshotError> {
        Ok(self.block_data(x, y, z)?.legacy_data)
    }
    pub fn biome(&self, x: i32, y: i32, z: i32) -> Result<&Key, SnapshotError> {
        let section = self.section(x, y, z)?;
        let biomes = section.biomes.as_ref().ok_or(SnapshotError::MissingBiome)?;
        Ok(&biomes[((((y & 15) >> 2) << 4) | ((z >> 2) << 2) | (x >> 2)) as usize])
    }
    pub fn column_biome(&self, x: i32, z: i32) -> Result<&Key, SnapshotError> {
        self.biome(x, 0, z)
    }
    pub fn biome_temperature(
        &self,
        x: i32,
        y: i32,
        z: i32,
        temperature: impl FnOnce(&Key, [i32; 3], i32) -> f32,
    ) -> Result<f64, SnapshotError> {
        let biome = self.biome(x, y, z)?;
        let world_pos = [(self.chunk_x << 4) | x, y, (self.chunk_z << 4) | z];
        Ok(f64::from(temperature(
            biome,
            world_pos,
            self.world.sea_level,
        )))
    }
    pub fn light(&self, sky: bool, x: i32, y: i32, z: i32) -> Result<u8, SnapshotError> {
        let section = self.section(x, y, z)?;
        let light = if sky {
            &section.sky_light
        } else {
            &section.emitted_light
        };
        let light = light.as_ref().ok_or(SnapshotError::MissingLight)?;
        let index = ((y & 15) << 7) | (z << 3) | (x >> 1);
        Ok((light[index as usize] >> ((x & 1) << 2)) & 15)
    }
    pub fn highest_block_y(&self, x: i32, z: i32) -> Result<i32, SnapshotError> {
        let heights = self
            .highest_taken
            .as_ref()
            .ok_or(SnapshotError::MissingHeightMap)?;
        Ok(heights[self.column(x, 0, z)?])
    }
    pub fn is_section_empty(&self, index: usize) -> Result<bool, SnapshotError> {
        self.sections
            .get(index)
            .map(|section| section.empty)
            .ok_or(SnapshotError::Section)
    }
    pub fn contains_block(&self, state: &BlockState) -> bool {
        self.sections
            .iter()
            .any(|section| section.blocks.contains(state))
    }
    pub fn contains_biome(&self, biome: &Key) -> Result<bool, SnapshotError> {
        let mut found = false;
        for section in &self.sections {
            found |= section
                .biomes
                .as_ref()
                .ok_or(SnapshotError::MissingBiome)?
                .contains(biome);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_section_quart_heightmap_and_light_nibbles() {
        let air = BlockState {
            material: "air".parse().unwrap(),
            properties: Default::default(),
            legacy_data: 0,
        };
        let mut blocks: BlockSection = vec![air; 4096].into_boxed_slice().try_into().unwrap();
        blocks[16 * 16 + 2 * 16 + 3].material = "stone".parse().unwrap();
        let mut biomes: BiomeSection = vec!["plains".parse().unwrap(); 64]
            .into_boxed_slice()
            .try_into()
            .unwrap();
        biomes[16 + 4 + 2] = "desert".parse().unwrap();
        let mut sky = Box::new([0; 2048]);
        sky[(1 << 7) | (2 << 3) | 1] = 0xb4;
        let section = ChunkSection {
            blocks,
            biomes: Some(biomes),
            sky_light: Some(sky),
            emitted_light: None,
            empty: false,
        };
        let mut heights = Box::new([0; 256]);
        heights[16 * 2 + 3] = -15;
        let snapshot = CraftChunkSnapshot::new(
            -1,
            1,
            SnapshotWorld {
                name: "World".into(),
                key: "overworld".parse().unwrap(),
                min_height: -16,
                max_height: 16,
                sea_level: 63,
            },
            42,
            vec![section],
            Some(heights),
        );
        assert_eq!(
            snapshot.block_type(3, -15, 2).unwrap().as_str(),
            "minecraft:stone"
        );
        assert_eq!(
            snapshot.biome(9, -11, 5).unwrap().as_str(),
            "minecraft:desert"
        );
        assert_eq!(snapshot.highest_block_y(3, 2), Ok(-15));
        assert_eq!(snapshot.light(true, 2, -15, 2), Ok(4));
        assert_eq!(snapshot.light(true, 3, -15, 2), Ok(11));
        assert_eq!(
            snapshot.light(false, 3, -15, 2),
            Err(SnapshotError::MissingLight)
        );
        assert_eq!(
            snapshot.block_data(16, -15, 2),
            Err(SnapshotError::Coordinates)
        );
        assert_eq!(snapshot.block_data(3, 16, 2), Err(SnapshotError::Section));
        assert_eq!(snapshot.is_section_empty(1), Err(SnapshotError::Section));
        assert_eq!(
            snapshot.biome_temperature(9, -11, 5, |_, pos, sea| {
                assert_eq!(pos, [-7, -11, 21]);
                assert_eq!(sea, 63);
                0.5
            }),
            Ok(0.5)
        );
    }
}
