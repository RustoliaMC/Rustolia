use super::{
    BlockState, Key, Location,
    persistence::{Compound, CraftPersistentDataContainer, Tag},
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructureBlock {
    pub position: [i32; 3],
    pub state: BlockState,
    pub data: Option<Compound>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftPalette {
    pub blocks: Vec<StructureBlock>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureEntity {
    pub position: [f64; 3],
    pub block_position: [i32; 3],
    pub data: Compound,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror {
    None,
    LeftRight,
    FrontBack,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub origin: [i32; 3],
    pub include_entities: bool,
    pub rotation: Rotation,
    pub mirror: Mirror,
    /// An unspecified palette delegates selection to the host's placement RNG.
    pub palette: Option<usize>,
    pub integrity: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftStructure {
    pub size: [i32; 3],
    pub palettes: Vec<CraftPalette>,
    pub entities: Vec<StructureEntity>,
    pub persistent_data: CraftPersistentDataContainer,
}

pub type BlockTransformer = dyn FnMut(StructureBlock) -> Option<StructureBlock>;
pub type EntityTransformer = dyn FnMut(StructureEntity) -> Option<StructureEntity>;

/// The world engine supplies the vanilla placement processors and registry-aware capture.
pub trait StructureWorld {
    fn place(
        &mut self,
        template: &CraftStructure,
        settings: &Placement,
        random: &mut dyn FnMut() -> f32,
        blocks: &mut [&mut BlockTransformer],
        entities: &mut [&mut EntityTransformer],
    ) -> io::Result<()>;
    fn capture(
        &mut self,
        origin: [i32; 3],
        size: [i32; 3],
        include_entities: bool,
        excluded: &Key,
    ) -> io::Result<(CraftPalette, Vec<StructureEntity>)>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidStructure {
    Integrity,
    Origin,
    Size,
    Palette,
}

impl From<InvalidStructure> for io::Error {
    fn from(error: InvalidStructure) -> Self {
        Self::new(io::ErrorKind::InvalidInput, format!("{error:?}"))
    }
}

impl CraftStructure {
    pub fn place(
        &self,
        world: &mut impl StructureWorld,
        settings: &Placement,
        random: &mut dyn FnMut() -> f32,
        blocks: &mut [&mut BlockTransformer],
        entities: &mut [&mut EntityTransformer],
    ) -> io::Result<()> {
        if !(0.0..=1.0).contains(&settings.integrity) {
            return Err(InvalidStructure::Integrity.into());
        }
        if settings
            .palette
            .is_some_and(|index| index >= self.palettes.len())
        {
            return Err(InvalidStructure::Palette.into());
        }
        world.place(self, settings, random, blocks, entities)
    }

    pub fn fill(
        &mut self,
        world: &mut impl StructureWorld,
        origin: [i32; 3],
        size: [i32; 3],
        include_entities: bool,
    ) -> io::Result<()> {
        if size.iter().any(|side| *side < 1) {
            return Err(InvalidStructure::Size.into());
        }
        let excluded = "structure_void".parse().expect("vanilla block key");
        let (palette, entities) = world.capture(origin, size, include_entities, &excluded)?;
        self.size = size;
        self.palettes = vec![palette];
        self.entities = if include_entities {
            entities
        } else {
            Vec::new()
        };
        Ok(())
    }

    pub fn fill_between(
        &mut self,
        world: &mut impl StructureWorld,
        first: &Location,
        second: &Location,
        include_entities: bool,
    ) -> io::Result<()> {
        if first.world.is_none()
            || first
                .position
                .iter()
                .chain(&second.position)
                .any(|n| !n.is_finite())
        {
            return Err(InvalidStructure::Origin.into());
        }
        let first = first.position.map(|pos| pos.floor() as i32);
        let second = second.position.map(|pos| pos.floor() as i32);
        let mut origin = [0; 3];
        let mut size = [0; 3];
        for axis in 0..3 {
            origin[axis] = first[axis].min(second[axis]);
            size[axis] = first[axis]
                .max(second[axis])
                .checked_sub(origin[axis])
                .ok_or(InvalidStructure::Size)?;
        }
        self.fill(world, origin, size, include_entities)
    }
}

pub type StructureHandle = Arc<RwLock<CraftStructure>>;

/// The codec boundary lets the host use its GZIP NBT and Minecraft data fixers.
pub trait StructureCodec {
    fn read_compressed(&self, input: &mut dyn Read) -> io::Result<Compound>;
    fn write_compressed(&self, root: &Compound, output: &mut dyn Write) -> io::Result<()>;
    fn decode_template(&self, root: Compound) -> io::Result<CraftStructure>;
    fn encode_template(&self, template: &CraftStructure) -> io::Result<Compound>;
}

#[derive(Default)]
pub struct CraftStructureManager {
    registered: BTreeMap<Key, Option<StructureHandle>>,
}

impl CraftStructureManager {
    pub fn create(&self) -> StructureHandle {
        Arc::default()
    }
    pub fn structures(&self) -> impl Iterator<Item = (&Key, &StructureHandle)> {
        self.registered
            .iter()
            .filter_map(|(key, handle)| handle.as_ref().map(|handle| (key, handle)))
    }
    pub fn get(&self, key: &Key) -> Option<StructureHandle> {
        self.registered.get(key)?.clone()
    }
    pub fn load(
        &mut self,
        key: Key,
        register: bool,
        load: impl FnOnce(&Key) -> io::Result<Option<CraftStructure>>,
    ) -> io::Result<Option<StructureHandle>> {
        Self::validate_key(&key)?;
        if let Some(handle) = self.get(&key) {
            return Ok(Some(handle));
        }
        let template = load(&key)?.map(|template| Arc::new(RwLock::new(template)));
        if register {
            self.registered.insert(key, template.clone());
        }
        Ok(template)
    }
    pub fn register(
        &mut self,
        key: Key,
        template: StructureHandle,
    ) -> io::Result<Option<StructureHandle>> {
        Self::validate_key(&key)?;
        Ok(self.registered.insert(key, Some(template)).flatten())
    }
    pub fn unregister(&mut self, key: &Key) -> io::Result<Option<StructureHandle>> {
        Self::validate_key(key)?;
        Ok(self.registered.remove(key).flatten())
    }
    fn validate_key(key: &Key) -> io::Result<()> {
        if key
            .parts()
            .1
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid structure key path",
            ));
        }
        Ok(())
    }
    pub fn structure_file(generated: &Path, key: &Key) -> io::Result<PathBuf> {
        Self::validate_key(key)?;
        let (namespace, path) = key.parts();
        Ok(generated
            .join(namespace)
            .join("structure")
            .join(format!("{path}.nbt")))
    }
    pub fn load_stream(
        codec: &impl StructureCodec,
        input: &mut dyn Read,
    ) -> io::Result<CraftStructure> {
        codec.decode_template(codec.read_compressed(input)?)
    }
    pub fn save_stream(
        codec: &impl StructureCodec,
        template: &CraftStructure,
        output: &mut dyn Write,
    ) -> io::Result<()> {
        codec.write_compressed(&codec.encode_template(template)?, output)
    }
    pub fn copy(
        codec: &impl StructureCodec,
        template: &CraftStructure,
    ) -> io::Result<CraftStructure> {
        codec.decode_template(codec.encode_template(template)?)
    }
    pub fn save_file(
        path: &Path,
        codec: &impl StructureCodec,
        template: &CraftStructure,
    ) -> io::Result<()> {
        if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Self::save_stream(codec, template, &mut std::fs::File::create(path)?)
    }
    pub fn delete(&mut self, generated: &Path, key: &Key, unregister: bool) -> io::Result<()> {
        let path = Self::structure_file(generated, key)?;
        if unregister {
            self.unregister(key)?;
        }
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

impl CraftStructure {
    pub fn to_nbt(&self, data_version: i32) -> io::Result<Compound> {
        fn ints(pos: [i32; 3]) -> Tag {
            Tag::List(pos.into_iter().map(Tag::Int).collect())
        }
        let mut root = Compound::from([
            ("size".into(), ints(self.size)),
            ("DataVersion".into(), Tag::Int(data_version)),
        ]);
        if !self.persistent_data.is_empty() {
            root.insert(
                "BukkitValues".into(),
                Tag::Compound(self.persistent_data.compound().clone()),
            );
        }
        let mut state_ids = Vec::<Vec<Tag>>::new();
        let mut blocks = Vec::new();
        if let Some(first) = self.palettes.first() {
            for palette in &self.palettes {
                if palette.blocks.len() != first.blocks.len() {
                    return Err(InvalidStructure::Palette.into());
                }
                state_ids.push(Vec::new());
            }
            for (index, block) in first.blocks.iter().enumerate() {
                for (palette, states) in self.palettes.iter().zip(&mut state_ids) {
                    let other = &palette.blocks[index];
                    if other.position != block.position || other.data != block.data {
                        return Err(InvalidStructure::Palette.into());
                    }
                    let mut tag = Compound::from([(
                        "Name".into(),
                        Tag::String(other.state.material.to_string().into()),
                    )]);
                    if !other.state.properties.is_empty() {
                        tag.insert(
                            "Properties".into(),
                            Tag::Compound(
                                other
                                    .state
                                    .properties
                                    .iter()
                                    .map(|(key, val)| {
                                        (key.clone(), Tag::String(val.clone().into()))
                                    })
                                    .collect(),
                            ),
                        );
                    }
                    states.push(Tag::Compound(tag));
                }
                let state = i32::try_from(index).map_err(|_| InvalidStructure::Palette)?;
                let mut tag = Compound::from([
                    ("pos".into(), ints(block.position)),
                    ("state".into(), Tag::Int(state)),
                ]);
                if let Some(data) = &block.data {
                    tag.insert("nbt".into(), Tag::Compound(data.clone()));
                }
                blocks.push(Tag::Compound(tag));
            }
        }
        if state_ids.len() > 1 {
            root.insert(
                "palettes".into(),
                Tag::List(state_ids.into_iter().map(Tag::List).collect()),
            );
        } else {
            root.insert(
                "palette".into(),
                Tag::List(state_ids.pop().unwrap_or_default()),
            );
        }
        root.insert("blocks".into(), Tag::List(blocks));
        root.insert(
            "entities".into(),
            Tag::List(
                self.entities
                    .iter()
                    .map(|entity| {
                        Tag::Compound(Compound::from([
                            (
                                "pos".into(),
                                Tag::List(
                                    entity
                                        .position
                                        .into_iter()
                                        .map(|v| Tag::Double(v.to_bits()))
                                        .collect(),
                                ),
                            ),
                            ("blockPos".into(), ints(entity.block_position)),
                            ("nbt".into(), Tag::Compound(entity.data.clone())),
                        ]))
                    })
                    .collect(),
            ),
        );
        Ok(root)
    }

    pub fn from_nbt(
        root: &Compound,
        mut resolve: impl FnMut(&Key, BTreeMap<String, String>) -> Option<BlockState>,
    ) -> io::Result<Self> {
        fn malformed() -> io::Error {
            io::Error::new(io::ErrorKind::InvalidData, "invalid structure template")
        }
        fn list(value: Option<&Tag>) -> io::Result<&[Tag]> {
            match value {
                Some(Tag::List(values)) => Ok(values),
                _ => Err(malformed()),
            }
        }
        fn compound(value: &Tag) -> io::Result<&Compound> {
            match value {
                Tag::Compound(values) => Ok(values),
                _ => Err(malformed()),
            }
        }
        fn int(value: &Tag) -> io::Result<i32> {
            match value {
                Tag::Int(v) => Ok(*v),
                _ => Err(malformed()),
            }
        }
        fn ints(value: Option<&Tag>) -> io::Result<[i32; 3]> {
            let [x, y, z] = list(value)? else {
                return Err(malformed());
            };
            Ok([int(x)?, int(y)?, int(z)?])
        }
        fn double(value: &Tag) -> io::Result<f64> {
            match value {
                Tag::Double(bits) => Ok(f64::from_bits(*bits)),
                _ => Err(malformed()),
            }
        }
        let size = ints(root.get("size"))?;
        let mut palettes = Vec::new();
        let palette_tags = match root.get("palettes") {
            Some(tag) => list(Some(tag))?
                .iter()
                .map(|item| list(Some(item)))
                .collect::<io::Result<Vec<_>>>()?,
            None => vec![list(root.get("palette"))?],
        };
        for palette in palette_tags {
            let mut states = Vec::new();
            for tag in palette {
                let tag = compound(tag)?;
                let Some(Tag::String(name)) = tag.get("Name") else {
                    return Err(malformed());
                };
                let key = name
                    .as_str()
                    .ok_or_else(malformed)?
                    .parse()
                    .map_err(|_| malformed())?;
                let mut properties = BTreeMap::new();
                if let Some(value) = tag.get("Properties") {
                    for (key, value) in compound(value)?.iter() {
                        let Tag::String(value) = value else {
                            return Err(malformed());
                        };
                        properties.insert(
                            key.clone(),
                            value.as_str().ok_or_else(malformed)?.to_owned(),
                        );
                    }
                }
                states.push(resolve(&key, properties).ok_or_else(malformed)?);
            }
            let mut blocks = Vec::new();
            for tag in list(root.get("blocks"))? {
                let tag = compound(tag)?;
                let pos = ints(tag.get("pos"))?;
                let index = usize::try_from(int(tag.get("state").ok_or_else(malformed)?)?)
                    .map_err(|_| malformed())?;
                let state = states.get(index).ok_or_else(malformed)?.clone();
                blocks.push(StructureBlock {
                    position: pos,
                    state,
                    data: tag.get("nbt").map(compound).transpose()?.cloned(),
                });
            }
            palettes.push(CraftPalette { blocks });
        }
        let mut entities = Vec::new();
        for entry in list(root.get("entities"))? {
            let entry = compound(entry)?;
            let [x, y, z] = list(entry.get("pos"))? else {
                return Err(malformed());
            };
            let data = compound(entry.get("nbt").ok_or_else(malformed)?)?.clone();
            entities.push(StructureEntity {
                position: [double(x)?, double(y)?, double(z)?],
                block_position: ints(entry.get("blockPos"))?,
                data,
            });
        }
        let persistent_data = CraftPersistentDataContainer::from_compound(
            root.get("BukkitValues")
                .map(compound)
                .transpose()?
                .cloned()
                .unwrap_or_default(),
        );
        Ok(Self {
            size,
            palettes,
            entities,
            persistent_data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn template_preserves_palettes_block_entity_data_and_pdc() {
        let key = |value: &str| value.parse::<Key>().unwrap();
        let make_block = |name| StructureBlock {
            position: [0, 0, 0],
            state: BlockState {
                material: key(name),
                properties: Default::default(),
                legacy_data: 0,
            },
            data: Some(Compound::from([(
                "id".into(),
                Tag::String("minecraft:chest".into()),
            )])),
        };
        let mut template = CraftStructure {
            size: [1; 3],
            palettes: vec![
                CraftPalette {
                    blocks: vec![make_block("stone")],
                },
                CraftPalette {
                    blocks: vec![make_block("granite")],
                },
            ],
            ..Default::default()
        };
        template.persistent_data.set(&key("test:owned"), true);
        let data = template.to_nbt(1).unwrap();
        let decoded = CraftStructure::from_nbt(&data, |key, properties| {
            Some(BlockState {
                material: key.clone(),
                properties,
                legacy_data: 0,
            })
        })
        .unwrap();
        assert_eq!(decoded, template);
    }

    #[test]
    fn manager_registers_shared_handles_and_validates_paths() {
        let mut manager = CraftStructureManager::default();
        let key = "example:houses/one".parse::<Key>().unwrap();
        let handle = manager.create();
        manager.register(key.clone(), handle.clone()).unwrap();
        assert!(Arc::ptr_eq(
            &manager
                .load(key.clone(), true, |_| panic!("cached"))
                .unwrap()
                .unwrap(),
            &handle
        ));
        assert_eq!(
            CraftStructureManager::structure_file(Path::new("generated"), &key).unwrap(),
            Path::new("generated/example/structure/houses/one.nbt")
        );
        assert!(
            manager
                .register("example:../one".parse().unwrap(), handle)
                .is_err()
        );
    }
}
