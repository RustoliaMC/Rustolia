use std::collections::BTreeMap;

pub const NIBBLE_BYTES: usize = 2048;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Nibble {
    pub state: i32,
    pub data: Option<Box<[u8; NIBBLE_BYTES]>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightError {
    SectionRange,
    SectionCount,
    NibbleLength,
    MissingNibble,
}
impl Nibble {
    pub fn from_saved(state: i32, data: Option<&[u8]>) -> Result<Self, LightError> {
        let data = data
            .map(|bytes| <[u8; NIBBLE_BYTES]>::try_from(bytes).map(Box::new))
            .transpose()
            .map_err(|_| LightError::NibbleLength)?;
        if data.is_none() && matches!(state, 2 | 3) {
            return Err(LightError::MissingNibble);
        }
        Ok(Self { state, data })
    }
    pub fn get(&self, index: usize) -> Option<u8> {
        if index >= NIBBLE_BYTES * 2 {
            return None;
        }
        let byte = self
            .data
            .as_ref()
            .and_then(|data| data.get(index / 2))
            .copied()
            .unwrap_or(0);
        Some((byte >> ((index & 1) * 4)) & 15)
    }
    pub fn save_state(&self) -> Result<Option<SavedNibble>, LightError> {
        match self.state {
            0 => Ok(None),
            1 => Ok(Some(SavedNibble::uninitialized())),
            state => {
                let data = self.data.as_ref().ok_or(LightError::MissingNibble)?;
                if data.iter().all(|byte| *byte == 0) {
                    return Ok((state == 2).then(SavedNibble::uninitialized));
                }
                Ok(Some(SavedNibble {
                    state: Some(state),
                    data: Some(data.to_vec()),
                }))
            }
        }
    }
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SavedNibble {
    pub state: Option<i32>,
    pub data: Option<Vec<u8>>,
}
impl SavedNibble {
    fn uninitialized() -> Self {
        Self {
            state: Some(1),
            data: None,
        }
    }
    fn read(&self) -> Result<Nibble, LightError> {
        Nibble::from_saved(self.state.unwrap_or_default(), self.data.as_deref())
    }
}

pub trait StarlightAbstractBlockState {
    fn conditionally_full_opaque(&self) -> bool;
}
pub trait StarlightChunk {
    fn block_nibbles(&self) -> &[Nibble];
    fn sky_nibbles(&self) -> &[Nibble];
    fn replace_light(&mut self, block: Vec<Nibble>, sky: Vec<Nibble>);
    fn block_emptiness_map(&self) -> Option<&[bool]>;
    fn sky_emptiness_map(&self) -> Option<&[bool]>;
    fn set_block_emptiness_map(&mut self, map: Option<Vec<bool>>);
    fn set_sky_emptiness_map(&mut self, map: Option<Vec<bool>>);
    fn is_light_correct(&self) -> bool;
    fn set_light_correct(&mut self, correct: bool);
}
pub trait StarlightSectionData {
    fn block_nibble(&self) -> &Nibble;
    fn sky_nibble(&self) -> &Nibble;
    fn set_block_nibble(&mut self, block: Nibble);
    fn set_sky_nibble(&mut self, sky: Nibble);
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LightChunk {
    pub block: Vec<Nibble>,
    pub sky: Vec<Nibble>,
    pub light_correct: bool,
    pub block_emptiness: Option<Vec<bool>>,
    pub sky_emptiness: Option<Vec<bool>>,
}
impl StarlightChunk for LightChunk {
    fn block_nibbles(&self) -> &[Nibble] {
        &self.block
    }
    fn sky_nibbles(&self) -> &[Nibble] {
        &self.sky
    }
    fn replace_light(&mut self, block: Vec<Nibble>, sky: Vec<Nibble>) {
        self.block = block;
        self.sky = sky;
    }
    fn block_emptiness_map(&self) -> Option<&[bool]> {
        self.block_emptiness.as_deref()
    }
    fn sky_emptiness_map(&self) -> Option<&[bool]> {
        self.sky_emptiness.as_deref()
    }
    fn set_block_emptiness_map(&mut self, map: Option<Vec<bool>>) {
        self.block_emptiness = map;
    }
    fn set_sky_emptiness_map(&mut self, map: Option<Vec<bool>>) {
        self.sky_emptiness = map;
    }
    fn is_light_correct(&self) -> bool {
        self.light_correct
    }
    fn set_light_correct(&mut self, correct: bool) {
        self.light_correct = correct;
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LightSection {
    pub block: Nibble,
    pub sky: Nibble,
}
impl StarlightSectionData for LightSection {
    fn block_nibble(&self) -> &Nibble {
        &self.block
    }
    fn sky_nibble(&self) -> &Nibble {
        &self.sky
    }
    fn set_block_nibble(&mut self, block: Nibble) {
        self.block = block;
    }
    fn set_sky_nibble(&mut self, sky: Nibble) {
        self.sky = sky;
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SavedLightSection<T> {
    pub y: Option<i8>,
    pub payload: Option<T>,
    pub block: SavedNibble,
    pub sky: SavedNibble,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SavedLight<T> {
    pub light_on: Option<bool>,
    pub version: Option<i32>,
    pub at_least_light: bool,
    pub sections: Vec<SavedLightSection<T>>,
}

#[derive(Debug, Clone, Copy)]
pub struct SaveUtil {
    min: i8,
    max: i8,
}
impl SaveUtil {
    pub const VERSION: i32 = 11;
    pub const VERSION_TAG: &str = "starlight.light_version";
    pub const BLOCK_TAG: &str = "starlight.blocklight_state";
    pub const SKY_TAG: &str = "starlight.skylight_state";

    pub fn new(min: i32, max: i32) -> Result<Self, LightError> {
        let min = i8::try_from(min).map_err(|_| LightError::SectionRange)?;
        let max = i8::try_from(max).map_err(|_| LightError::SectionRange)?;
        if min > max {
            return Err(LightError::SectionRange);
        }
        Ok(Self { min, max })
    }
    fn index(&self, y: i8) -> Result<usize, LightError> {
        if !(self.min..=self.max).contains(&y) {
            return Err(LightError::SectionRange);
        }
        Ok((i16::from(y) - i16::from(self.min)) as usize)
    }
    pub fn save<T: Clone>(
        &self,
        chunk: &impl StarlightChunk,
        tag: &mut SavedLight<T>,
        server: bool,
    ) -> Result<(), LightError> {
        let lit = chunk.is_light_correct() || !server;
        if lit {
            tag.light_on = Some(false);
        }
        let mut sections = BTreeMap::new();
        for mut section in tag.sections.iter().cloned() {
            section.block.data = None;
            section.sky.data = None;
            if section.y.is_some()
                || section.payload.is_some()
                || section.block.state.is_some()
                || section.sky.state.is_some()
            {
                let y = section.y.unwrap_or_default();
                self.index(y)?;
                sections.insert(y, section);
            }
        }
        if lit && tag.at_least_light {
            for y in self.min..=self.max {
                let index = self.index(y)?;
                let block = chunk
                    .block_nibbles()
                    .get(index)
                    .ok_or(LightError::SectionCount)?
                    .save_state()?;
                let sky = chunk
                    .sky_nibbles()
                    .get(index)
                    .ok_or(LightError::SectionCount)?
                    .save_state()?;
                if block.is_some() || sky.is_some() {
                    let section = sections.entry(y).or_insert_with(|| SavedLightSection {
                        y: Some(y),
                        payload: None,
                        block: SavedNibble::default(),
                        sky: SavedNibble::default(),
                    });
                    if let Some(block) = block {
                        section.block = block;
                    }
                    if let Some(sky) = sky {
                        section.sky = sky;
                    }
                }
            }
        }
        tag.sections = sections.into_values().collect();
        if lit {
            tag.version = Some(Self::VERSION);
        }
        Ok(())
    }
    pub fn load<T>(
        &self,
        tag: &SavedLight<T>,
        chunk: &mut impl StarlightChunk,
        has_sky: bool,
    ) -> Result<(), LightError> {
        chunk.set_light_correct(false);
        let size = self.index(self.max)? + 1;
        let mut block = vec![Nibble::default(); size];
        let mut sky = vec![Nibble::default(); size];
        let lit = tag.light_on.is_some() && tag.version == Some(Self::VERSION);
        if lit && tag.at_least_light {
            for section in &tag.sections {
                let index = self.index(section.y.unwrap_or_default())?;
                block[index] = section.block.read()?;
                if has_sky {
                    sky[index] = section.sky.read()?;
                }
            }
        }
        chunk.replace_light(block, sky);
        chunk.set_light_correct(lit);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_section_relights_and_skyless_world_ignores_sky_bytes() {
        let util = SaveUtil::new(-2, -1).unwrap();
        let mut chunk = LightChunk::default();
        let mut tag = SavedLight {
            light_on: Some(false),
            version: Some(SaveUtil::VERSION),
            at_least_light: true,
            sections: vec![SavedLightSection::<()> {
                y: Some(-1),
                sky: SavedNibble {
                    state: Some(3),
                    data: Some(vec![0; 2]),
                },
                ..SavedLightSection::default()
            }],
        };
        assert_eq!(
            util.load(&tag, &mut chunk, true),
            Err(LightError::NibbleLength)
        );
        util.load(&tag, &mut chunk, false).unwrap();
        assert!(chunk.light_correct);
        assert_eq!(chunk.sky, [Nibble::default(), Nibble::default()]);
        tag.sections[0].y = Some(0);
        assert_eq!(
            util.load(&tag, &mut chunk, false),
            Err(LightError::SectionRange)
        );
        assert!(!chunk.light_correct);
    }

    #[test]
    fn tagged_lighting_round_trip_and_nibble_states() {
        let util = SaveUtil::new(-1, 0).unwrap();
        let mut chunk = LightChunk {
            block: vec![
                Nibble {
                    state: 2,
                    data: Some(Box::new([0x12; NIBBLE_BYTES])),
                },
                Nibble::default(),
            ],
            sky: vec![
                Nibble::default(),
                Nibble {
                    state: 2,
                    data: Some(Box::new([0; NIBBLE_BYTES])),
                },
            ],
            light_correct: true,
            ..LightChunk::default()
        };
        let mut tag = SavedLight::<()> {
            at_least_light: true,
            ..SavedLight::default()
        };
        util.save(&chunk, &mut tag, true).unwrap();
        assert_eq!(tag.light_on, Some(false));
        assert_eq!(tag.version, Some(11));
        assert_eq!(tag.sections[1].sky, SavedNibble::uninitialized());
        util.load(&tag, &mut chunk, true).unwrap();
        assert_eq!(chunk.block[0].get(0), Some(2));
        assert_eq!(chunk.block[0].get(1), Some(1));
        assert!(chunk.light_correct);
        tag.sections[0].block.data = Some(vec![1]);
        assert_eq!(
            util.load(&tag, &mut chunk, false),
            Err(LightError::NibbleLength)
        );
        assert!(!chunk.light_correct);
        tag.at_least_light = false;
        util.load(&tag, &mut chunk, false).unwrap();
        assert!(chunk.light_correct);
        assert_eq!(chunk.block[0], Nibble::default());
    }
}
