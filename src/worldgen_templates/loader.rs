//! Directory and resource-pack sources for structure template NBT.

use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use flate2::read::MultiGzDecoder;

use crate::{
    nbt::{self, Compound, Limits, Tag},
    packs::{PackType, ResourceId, resources::ResourceManager},
    phys::BlockPos,
    registry::RegistrySnapshot,
};

use super::{codec::*, processors::StructureBlockInfo, rule_tests::BlockStateSpec};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemplateFileConverter {
    prefix: String,
    extension: String,
}

impl TemplateFileConverter {
    pub fn new(prefix: &str, extension: &str) -> io::Result<Self> {
        if !crate::packs::valid_path(prefix)
            || !extension.starts_with('.')
            || !crate::packs::valid_segment(extension)
        {
            return Err(invalid("invalid structure file converter"));
        }
        Ok(Self {
            prefix: prefix.into(),
            extension: extension.into(),
        })
    }

    pub fn nbt() -> Self {
        Self {
            prefix: "structure".into(),
            extension: ".nbt".into(),
        }
    }

    pub fn snbt() -> Self {
        Self {
            prefix: "structure".into(),
            extension: ".snbt".into(),
        }
    }

    pub fn id_to_file(&self, id: &ResourceId) -> io::Result<ResourceId> {
        if !crate::packs::valid_path(id.path()) {
            return Err(invalid(format!("invalid structure ID {id}")));
        }
        ResourceId::new(
            id.namespace(),
            format!("{}/{}{}", self.prefix, id.path(), self.extension),
        )
    }

    pub fn file_to_id(&self, file: &ResourceId) -> Option<ResourceId> {
        let path = file
            .path()
            .strip_prefix(&self.prefix)?
            .strip_prefix('/')?
            .strip_suffix(&self.extension)?;
        ResourceId::new(file.namespace(), path).ok()
    }
}

#[derive(Clone, Debug)]
pub struct TemplatePathFactory {
    source_dir: PathBuf,
}

impl TemplatePathFactory {
    pub fn new(source_dir: impl Into<PathBuf>) -> Self {
        Self {
            source_dir: source_dir.into(),
        }
    }

    pub fn for_pack(source_dir: impl AsRef<Path>, pack_type: PackType) -> Self {
        Self::new(source_dir.as_ref().join(pack_type.directory()))
    }

    pub fn path_for_template(
        &self,
        id: &ResourceId,
        converter: &TemplateFileConverter,
    ) -> io::Result<PathBuf> {
        self.path_for_resource(&converter.id_to_file(id)?)
    }

    pub fn path_for_resource(&self, id: &ResourceId) -> io::Result<PathBuf> {
        if !crate::packs::valid_segment(id.namespace()) || !crate::packs::valid_path(id.path()) {
            return Err(invalid(format!("invalid structure resource path {id}")));
        }
        if !id.path().split('/').all(portable_segment) {
            return Err(invalid(format!(
                "structure resource path {id} is not portable"
            )));
        }
        Ok(self.source_dir.join(id.namespace()).join(id.path()))
    }
}

fn portable_segment(segment: &str) -> bool {
    if segment.ends_with('.') {
        return false;
    }
    let stem = segment.split('.').next().unwrap_or_default();
    if matches!(stem, "com" | "con" | "prn" | "aux" | "nul") {
        return false;
    }
    !matches!(
        stem.as_bytes(),
        [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
    )
}

/// Loads serialized structure data. A host decoder can apply its structure
/// data fixer and build its registry-backed template from the returned NBT.
pub trait TemplateSource {
    fn load(&self, id: &ResourceId) -> io::Result<Option<Compound>>;
    fn list(&self) -> io::Result<Vec<ResourceId>>;

    fn load_decoded<T>(
        &self,
        id: &ResourceId,
        decode: impl FnOnce(Compound, i32) -> io::Result<T>,
    ) -> io::Result<Option<T>>
    where
        Self: Sized,
    {
        self.load(id)?
            .map(|tag| {
                let version = tag
                    .get("DataVersion")
                    .and_then(|tag| nbt_int(tag).ok())
                    .unwrap_or(500);
                decode(tag, version)
            })
            .transpose()
    }
    fn load_template(
        &self,
        id: &ResourceId,
        registry: &RegistrySnapshot,
        update: impl FnOnce(Compound, i32) -> io::Result<Compound>,
    ) -> io::Result<Option<LoadedStructureTemplate>>
    where
        Self: Sized,
    {
        self.load_decoded(id, |tag, version| {
            let updated = update(tag, version)?;
            LoadedStructureTemplate::read(&updated, registry)
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureEntityInfo {
    pub pos: [f64; 3],
    pub block_pos: BlockPos,
    pub nbt: Compound,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedStructureTemplate {
    pub size: BlockPos,
    pub palettes: Vec<Vec<StructureBlockInfo>>,
    pub entities: Vec<StructureEntityInfo>,
    pub bukkit_values: Compound,
}

fn nbt_int(tag: &Tag) -> io::Result<i32> {
    match tag {
        Tag::Float(_) | Tag::Double(_) => {
            let value = double(tag)?;
            let integer = value as i32;
            Ok(integer.wrapping_sub(i32::from(value < f64::from(integer))))
        }
        _ => int(tag),
    }
}

fn as_compound(tag: &Tag) -> Option<&Compound> {
    object(tag).ok()
}

fn as_list(tag: &Tag) -> Option<&[Tag]> {
    match tag {
        Tag::List(tags) => Some(tags),
        _ => None,
    }
}

fn position<T: Default>(tag: Option<&Tag>, decode: impl Fn(&Tag) -> io::Result<T>) -> [T; 3] {
    let list = tag.and_then(as_list).unwrap_or_default();
    std::array::from_fn(|i| {
        list.get(i)
            .and_then(|tag| decode(tag).ok())
            .unwrap_or_default()
    })
}

impl LoadedStructureTemplate {
    /// Read a structure after the host has applied its data fixer.
    pub fn read(tag: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let air = registry
            .default_block_state("minecraft:air")
            .ok_or_else(|| invalid("structure registry lacks air"))?;
        let blocks = tag.get("blocks").and_then(as_list).unwrap_or_default();
        let read_palette = |palette: &[Tag]| {
            let states: Vec<_> = palette
                .iter()
                .map(|tag| {
                    if matches!(tag, Tag::Compound(_)) {
                        BlockStateSpec::from_nbt(tag)
                            .ok()
                            .and_then(|state| state.resolve(registry))
                            .unwrap_or(air)
                    } else {
                        air
                    }
                })
                .collect();
            let mut blocks: Vec<_> = blocks
                .iter()
                .filter_map(as_compound)
                .map(|block| {
                    let index = block
                        .get("state")
                        .and_then(|tag| nbt_int(tag).ok())
                        .unwrap_or(0);
                    StructureBlockInfo {
                        pos: position(block.get("pos"), nbt_int),
                        state: states.get(index as usize).copied().unwrap_or(air),
                        nbt: block.get("nbt").and_then(as_compound).cloned(),
                    }
                })
                .collect();
            blocks.sort_by_key(|block| {
                let rank = if block.nbt.is_some() {
                    2
                } else if registry
                    .block_metadata(block.state)
                    .is_some_and(|metadata| !metadata.dynamic_shape && metadata.full_collision)
                {
                    0
                } else {
                    1
                };
                let [x, y, z] = block.pos;
                (rank, y, x, z)
            });
            blocks
        };
        let palettes = if let Some(palettes) = tag.get("palettes").and_then(as_list) {
            palettes
                .iter()
                .map(|palette| read_palette(as_list(palette).unwrap_or_default()))
                .collect()
        } else {
            vec![read_palette(
                tag.get("palette").and_then(as_list).unwrap_or_default(),
            )]
        };
        let entities = tag
            .get("entities")
            .and_then(as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(as_compound)
            .filter_map(|entity| {
                Some(StructureEntityInfo {
                    pos: position(entity.get("pos"), double),
                    block_pos: position(entity.get("blockPos"), nbt_int),
                    nbt: as_compound(entity.get("nbt")?)?.clone(),
                })
            })
            .collect();
        Ok(Self {
            size: position(tag.get("size"), nbt_int),
            palettes,
            entities,
            bukkit_values: tag
                .get("BukkitValues")
                .and_then(as_compound)
                .cloned()
                .unwrap_or_default(),
        })
    }
}

pub fn read_structure(input: impl Read, limits: Limits) -> io::Result<Compound> {
    let bytes = bounded_read(MultiGzDecoder::new(input), limits.max_bytes)?;
    nbt::read_file(&bytes, limits).map_err(|error| invalid(error.to_string()))
}

fn bounded_read(input: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("template exceeds read limit"));
    }
    Ok(bytes)
}

fn read_text_structure(input: impl Read, limits: Limits) -> io::Result<Compound> {
    let bytes = bounded_read(input, limits.max_bytes)?;
    let input = std::str::from_utf8(&bytes).map_err(|error| invalid(error.to_string()))?;
    unpack_text_structure(nbt::snbt::compound(input)?)
}

fn unpack_text_structure(mut template: Compound) -> io::Result<Compound> {
    let version = template
        .get("DataVersion")
        .and_then(|tag| nbt_int(tag).ok())
        .unwrap_or(-1);
    let palette = optional(&template, "palette", |tag| list(tag, text))?.unwrap_or_default();
    let mut indices = HashMap::new();
    for (index, key) in palette.iter().enumerate() {
        let index = i32::try_from(index).map_err(|_| invalid("structure palette is too large"))?;
        if indices.insert(key.clone(), index).is_some() {
            return Err(invalid(format!("duplicate structure palette entry {key}")));
        }
    }
    if let Some(palettes) = template.get("palettes") {
        let palettes = list(palettes, |palette_map| {
            let map = object(palette_map)?;
            list_tag(&palette, |key| {
                unpack_state(&text(field(map, key)?)?, version)
            })
        })?;
        template.insert("palettes", Tag::List(palettes));
        template.remove_utf16(&"palette".encode_utf16().collect::<Vec<_>>());
    } else {
        template.insert(
            "palette",
            list_tag(&palette, |value| unpack_state(value, version))?,
        );
    }
    if let Some(data) = template.remove_utf16(&"data".encode_utf16().collect::<Vec<_>>()) {
        let blocks = list(&data, |entry| {
            let mut block = object(entry)?.clone();
            let key = text(field(&block, "state")?)?;
            let index = indices
                .get(&key)
                .ok_or_else(|| invalid(format!("structure palette is missing {key}")))?;
            block.insert("state", Tag::Int(*index));
            Ok(Tag::Compound(block))
        })?;
        template.insert("blocks", Tag::List(blocks));
    }
    Ok(template)
}

fn unpack_state(state: &str, version: i32) -> io::Result<Tag> {
    let (id_key, properties_key) = if version >= 5006 {
        ("id", "properties")
    } else {
        ("Name", "Properties")
    };
    let (name, properties) = state.split_once('{').unwrap_or((state, ""));
    let mut result: Compound = [(id_key, string(name))].into_iter().collect();
    let mut values = Compound::new();
    if !properties.is_empty() {
        let end = properties
            .find('}')
            .ok_or_else(|| invalid("unclosed structure palette properties"))?;
        for property in properties[..end].split(',').filter(|part| !part.is_empty()) {
            let mut parts = property.split(':').filter(|part| !part.is_empty());
            if let (Some(name), Some(value), None) = (parts.next(), parts.next(), parts.next()) {
                values.insert(name, string(value));
            }
        }
    }
    if !values.is_empty() {
        result.insert(properties_key, Tag::Compound(values));
    }
    Ok(Tag::Compound(result))
}

pub struct DirectoryTemplateSource {
    paths: TemplatePathFactory,
    converter: TemplateFileConverter,
    load_as_text: bool,
    limits: Limits,
}

impl DirectoryTemplateSource {
    pub fn new(
        paths: TemplatePathFactory,
        converter: TemplateFileConverter,
        load_as_text: bool,
    ) -> Self {
        Self {
            paths,
            converter,
            load_as_text,
            limits: Limits::uncompressed(),
        }
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }
}

impl TemplateSource for DirectoryTemplateSource {
    fn load(&self, id: &ResourceId) -> io::Result<Option<Compound>> {
        let path = self.paths.path_for_template(id, &self.converter)?;
        if !self.paths.source_dir.is_dir() {
            return Ok(None);
        }
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !path.starts_with(self.paths.source_dir.canonicalize()?) {
            return Err(invalid(format!(
                "structure {id} resolves outside its source directory"
            )));
        }
        if !path.is_file() {
            return Ok(None);
        }
        let input = File::open(path)?;
        if self.load_as_text {
            read_text_structure(input, self.limits).map(Some)
        } else {
            read_structure(input, self.limits).map(Some)
        }
    }

    fn list(&self) -> io::Result<Vec<ResourceId>> {
        if !self.paths.source_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut ids = BTreeSet::new();
        for entry in fs::read_dir(&self.paths.source_dir)? {
            let entry = entry?;
            let namespace = entry.file_name();
            let Some(namespace) = namespace
                .to_str()
                .filter(|name| crate::packs::valid_segment(name))
            else {
                continue;
            };
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let prefix = entry.path().join(&self.converter.prefix);
            let mut pending = vec![(prefix, self.converter.prefix.clone())];
            while let Some((path, relative)) = pending.pop() {
                let metadata = match path.symlink_metadata() {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                if metadata.is_dir() {
                    for child in fs::read_dir(path)? {
                        let child = child?;
                        if let Some(name) = child.file_name().to_str().filter(|name| {
                            crate::packs::valid_segment(name) && portable_segment(name)
                        }) {
                            pending.push((child.path(), format!("{relative}/{name}")));
                        }
                    }
                } else if metadata.is_file()
                    && let Some(id) = self
                        .converter
                        .file_to_id(&ResourceId::new(namespace, relative)?)
                {
                    ids.insert(id);
                }
            }
        }
        Ok(ids.into_iter().collect())
    }
}

pub struct ResourceManagerTemplateSource {
    resource_manager: Arc<dyn ResourceManager>,
    converter: TemplateFileConverter,
    limits: Limits,
}

impl ResourceManagerTemplateSource {
    pub fn new(
        resource_manager: Arc<dyn ResourceManager>,
        converter: TemplateFileConverter,
    ) -> Self {
        Self {
            resource_manager,
            converter,
            limits: Limits::uncompressed(),
        }
    }

    pub fn set_resource_manager(&mut self, resource_manager: Arc<dyn ResourceManager>) {
        self.resource_manager = resource_manager;
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }
}

impl TemplateSource for ResourceManagerTemplateSource {
    fn load(&self, id: &ResourceId) -> io::Result<Option<Compound>> {
        let file = self.converter.id_to_file(id)?;
        match self.resource_manager.open(&file) {
            Ok(input) => read_structure(input, self.limits).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn list(&self) -> io::Result<Vec<ResourceId>> {
        let resources = self
            .resource_manager
            .list_resources(&self.converter.prefix, &|id| {
                id.path().ends_with(&self.converter.extension)
            })?;
        Ok(resources
            .keys()
            .filter_map(|file| self.converter.file_to_id(file))
            .collect())
    }
}
