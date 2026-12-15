//! Pack detection, discovery, metadata and low-to-high-priority selection.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};

use super::{
    FeatureFlagsMetadataSection, OverlayMetadataSection, PackHandle, PackLocationInfo,
    PackSelectionConfig, PackType, ResourceId, VanillaPackResources, VanillaPackResourcesBuilder,
    metadata::pack::{InclusiveRange, PackFormat, PackMetadataSection},
    path_pack::{PackPath, PathResourcesSupplier},
    resources::ResourceMetadata,
    zip_pack::FileResourcesSupplier,
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

impl KnownPack {
    pub const VANILLA_NAMESPACE: &'static str = "minecraft";

    pub fn vanilla(id: impl Into<String>) -> Self {
        Self {
            namespace: Self::VANILLA_NAMESPACE.into(),
            id: id.into(),
            version: "26.3".into(),
        }
    }
    pub fn is_vanilla(&self) -> bool {
        self.namespace == Self::VANILLA_NAMESPACE
    }
    pub fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        let fields = [&self.namespace, &self.id, &self.version];
        if fields
            .iter()
            .any(|field| field.encode_utf16().count() > 32767)
        {
            return Err(super::invalid("known pack string exceeds UTF-16 limit"));
        }
        fields
            .into_iter()
            .for_each(|field| crate::protocol::put_string(out, field));
        Ok(())
    }
    pub fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let mut field = || crate::protocol::read_string(input, 32767).map(str::to_owned);
        Ok(Self {
            namespace: field()?,
            id: field()?,
            version: field()?,
        })
    }
}

impl fmt::Display for KnownPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.namespace, self.id, self.version)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackCompatibility {
    TooOld,
    TooNew,
    Unknown,
    Compatible,
}

impl PackCompatibility {
    pub fn for_version(range: InclusiveRange<PackFormat>, current: PackFormat) -> Self {
        if range.min.major == i32::MAX {
            Self::Unknown
        } else if range.max < current {
            Self::TooOld
        } else if current < range.min {
            Self::TooNew
        } else {
            Self::Compatible
        }
    }
    pub fn is_compatible(self) -> bool {
        self == Self::Compatible
    }
    fn key(self) -> &'static str {
        match self {
            Self::TooOld => "old",
            Self::TooNew => "new",
            Self::Unknown => "unknown",
            Self::Compatible => "compatible",
        }
    }
    pub fn description(self) -> Value {
        json!({"translate": format!("pack.incompatible.{}", self.key()), "color": "gray"})
    }
    pub fn confirmation(self) -> Value {
        json!({"translate": format!("pack.incompatible.confirm.{}", self.key())})
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PackSource {
    #[default]
    Default,
    BuiltIn,
    Feature,
    World,
    Server,
}

impl PackSource {
    pub fn should_add_automatically(self) -> bool {
        self != Self::Feature
    }
    pub fn decorate(self, description: Value) -> Value {
        let suffix = match self {
            Self::Default => return description,
            Self::BuiltIn => "builtin",
            Self::Feature => "feature",
            Self::World => "world",
            Self::Server => "server",
        };
        json!({"translate": "pack.nameAndSource", "color": "gray", "with": [description, {"translate": format!("pack.source.{suffix}")}]})
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Position {
    Top,
    Bottom,
}

impl Position {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub fn insert<T>(
        self,
        list: &mut Vec<T>,
        value: T,
        config: impl Fn(&T) -> PackSelectionConfig,
        reverse: bool,
    ) -> usize {
        let anchored = |item: &T| {
            let config = config(item);
            config.fixed_position && config.default_position == self
        };
        let side = if reverse { self.opposite() } else { self };
        let index = match side {
            Self::Bottom => list.iter().take_while(|item| anchored(item)).count(),
            Self::Top => list.len() - list.iter().rev().take_while(|item| anchored(item)).count(),
        };
        list.insert(index, value);
        index
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackMetadata {
    pub description: Value,
    pub compatibility: PackCompatibility,
    pub requested_features: BTreeSet<ResourceId>,
    pub overlays: Vec<String>,
}

pub trait ResourcesSupplier: Send + Sync {
    fn open_metadata(&self, location: &PackLocationInfo) -> io::Result<PackHandle>;
    fn open_resources(
        &self,
        location: &PackLocationInfo,
        metadata: &PackMetadata,
    ) -> io::Result<Vec<PackHandle>>;
}

#[derive(Clone)]
pub struct Pack {
    pub location: PackLocationInfo,
    pub metadata: PackMetadata,
    pub selection_config: PackSelectionConfig,
    resources: Arc<dyn ResourcesSupplier>,
}

impl Pack {
    pub fn new(
        location: PackLocationInfo,
        resources: Arc<dyn ResourcesSupplier>,
        metadata: PackMetadata,
        selection_config: PackSelectionConfig,
    ) -> Self {
        Self {
            location,
            resources,
            metadata,
            selection_config,
        }
    }

    pub fn read_meta_and_create(
        location: PackLocationInfo,
        resources: Arc<dyn ResourcesSupplier>,
        kind: PackType,
        selection_config: PackSelectionConfig,
    ) -> io::Result<Option<Self>> {
        let metadata = Self::read_pack_metadata(&location, &*resources, kind.format(), kind)?;
        Ok(metadata.map(|metadata| Self::new(location, resources, metadata, selection_config)))
    }

    pub fn read_pack_metadata(
        location: &PackLocationInfo,
        resources: &dyn ResourcesSupplier,
        current: PackFormat,
        kind: PackType,
    ) -> io::Result<Option<PackMetadata>> {
        let pack = resources.open_metadata(location)?;
        let result = (|| {
            let metadata = pack.metadata()?;
            let section = PackMetadataSection::for_pack_type(kind)
                .read(&metadata)
                .or_else(|_| PackMetadataSection::FALLBACK_TYPE.read(&metadata))?;
            let Some(section) = section else {
                return Ok(None);
            };
            let features = FeatureFlagsMetadataSection::TYPE
                .read(&metadata)?
                .unwrap_or_default();
            let overlays = OverlayMetadataSection::for_pack_type(kind)
                .read(&metadata)?
                .unwrap_or_default();
            Ok(Some(PackMetadata {
                description: section.description,
                compatibility: PackCompatibility::for_version(section.supported_formats, current),
                requested_features: features.flags,
                overlays: overlays.overlays_for_version(current),
            }))
        })();
        pack.close();
        result
    }

    pub fn id(&self) -> &str {
        &self.location.id
    }
    pub fn title(&self) -> &Value {
        &self.location.title
    }
    pub fn description(&self) -> &Value {
        &self.metadata.description
    }
    pub fn chat_link(&self, enabled: bool) -> Value {
        self.location.chat_link(enabled, self.description().clone())
    }
    pub fn is_required(&self) -> bool {
        self.selection_config.required
    }
    pub fn is_fixed_position(&self) -> bool {
        self.selection_config.fixed_position
    }
    pub fn default_position(&self) -> Position {
        self.selection_config.default_position
    }
    pub fn source(&self) -> PackSource {
        self.location.source
    }
    pub fn compatibility(&self) -> PackCompatibility {
        self.metadata.compatibility
    }
    pub fn requested_features(&self) -> &BTreeSet<ResourceId> {
        &self.metadata.requested_features
    }
    pub fn open_metadata(&self) -> io::Result<PackHandle> {
        self.resources.open_metadata(&self.location)
    }
    pub fn open(&self) -> io::Result<Vec<PackHandle>> {
        self.resources
            .open_resources(&self.location, &self.metadata)
    }
}

impl PartialEq for Pack {
    fn eq(&self, other: &Self) -> bool {
        self.location == other.location
    }
}

pub trait RepositorySource: Send + Sync {
    fn load_packs(&self, output: &mut dyn FnMut(Pack));
}

impl<F> RepositorySource for F
where
    F: Fn(&mut dyn FnMut(Pack)) + Send + Sync,
{
    fn load_packs(&self, output: &mut dyn FnMut(Pack)) {
        self(output);
    }
}

type SymlinkRule = dyn Fn(&Path) -> bool + Send + Sync;

#[derive(Clone)]
pub struct PackDetector {
    allowed_symlink_target: Arc<SymlinkRule>,
}

impl Default for PackDetector {
    fn default() -> Self {
        Self::new(|_| false)
    }
}

impl PackDetector {
    pub fn new(allow_symlink_target: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Self {
        Self {
            allowed_symlink_target: Arc::new(allow_symlink_target),
        }
    }

    fn permitted_target(&self, link: &Path) -> io::Result<Option<PathBuf>> {
        let target = fs::read_link(link)?;
        Ok((self.allowed_symlink_target)(&target).then(|| {
            if target.is_absolute() {
                target.clone()
            } else {
                link.parent().unwrap_or(Path::new("")).join(&target)
            }
        }))
    }

    fn validate_directory(&self, root: &Path) -> io::Result<bool> {
        let mut paths = vec![root.to_path_buf()];
        while let Some(dir) = paths.pop() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    paths.push(entry.path());
                } else if kind.is_symlink() && self.permitted_target(&entry.path())?.is_none() {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub fn detect_pack_resources(
        &self,
        content: &PackPath,
    ) -> io::Result<Option<Arc<dyn ResourcesSupplier>>> {
        let mut content = content.clone();
        if let PackPath::Host(path) = &content {
            let attrs = match fs::symlink_metadata(path) {
                Ok(attrs) => attrs,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            };
            if attrs.is_symlink() {
                let Some(target) = self.permitted_target(path)? else {
                    return Ok(None);
                };
                if fs::symlink_metadata(&target)?.is_symlink() {
                    return Ok(None);
                }
                content = target.into();
            }
        }
        if content.is_dir() {
            if let PackPath::Host(path) = &content
                && !self.validate_directory(path)?
            {
                return Ok(None);
            }
            if content
                .join(super::PACK_META)
                .is_some_and(|path| path.is_file())
            {
                return Ok(Some(Arc::new(PathResourcesSupplier(content))));
            }
        } else if content.is_file()
            && content
                .file_name()
                .is_some_and(|name| name.ends_with(".zip"))
            && let Some(path) = content.io_path()
        {
            return Ok(Some(Arc::new(FileResourcesSupplier(path.to_path_buf()))));
        }
        Ok(None)
    }
}

pub struct FolderRepositorySource {
    pub folder: PathBuf,
    pub pack_type: PackType,
    pub source: PackSource,
    pub detector: PackDetector,
}

pub struct FolderPackDetector(pub PackDetector);

impl FolderPackDetector {
    pub fn detect_pack_resources(
        &self,
        content: &PackPath,
    ) -> io::Result<Option<Arc<dyn ResourcesSupplier>>> {
        self.0.detect_pack_resources(content)
    }
}

impl FolderRepositorySource {
    pub fn new(
        folder: impl Into<PathBuf>,
        pack_type: PackType,
        source: PackSource,
        detector: PackDetector,
    ) -> Self {
        Self {
            folder: folder.into(),
            pack_type,
            source,
            detector,
        }
    }

    pub fn discover_packs(
        folder: &PackPath,
        detector: &PackDetector,
        mut output: impl FnMut(PackPath, Arc<dyn ResourcesSupplier>),
    ) -> io::Result<()> {
        for content in folder.read_dir()? {
            if let Ok(Some(supplier)) = detector.detect_pack_resources(&content) {
                output(content, supplier);
            }
        }
        Ok(())
    }
}

impl RepositorySource for FolderRepositorySource {
    fn load_packs(&self, output: &mut dyn FnMut(Pack)) {
        if fs::create_dir_all(&self.folder).is_err() {
            return;
        }
        let _ = Self::discover_packs(
            &self.folder.clone().into(),
            &self.detector,
            |content, supplier| {
                let Some(name) = content.file_name() else {
                    return;
                };
                let location = PackLocationInfo {
                    id: format!("file/{name}"),
                    title: json!(name),
                    source: self.source,
                    known_pack_info: None,
                };
                let config = PackSelectionConfig {
                    required: false,
                    default_position: Position::Top,
                    fixed_position: false,
                };
                if let Ok(Some(pack)) =
                    Pack::read_meta_and_create(location, supplier, self.pack_type, config)
                {
                    output(pack);
                }
            },
        );
    }
}

pub trait BuiltInPackSource: Send + Sync {
    const VANILLA_ID: &'static str = "vanilla";
    const TESTS_ID: &'static str = "tests";
    fn pack_type(&self) -> PackType;
    fn vanilla_pack(&self) -> &VanillaPackResources;
    fn pack_dir(&self) -> &ResourceId;
    fn detector(&self) -> &PackDetector;
    fn create_vanilla_pack(&self, supplier: Arc<dyn ResourcesSupplier>) -> Option<Pack>;
    fn create_builtin_pack(
        &self,
        id: &str,
        supplier: Arc<dyn ResourcesSupplier>,
        title: Value,
    ) -> Option<Pack>;
    fn title(&self, id: &str) -> Value {
        json!(id)
    }

    fn load_built_in_packs(&self, output: &mut dyn FnMut(Pack)) {
        if let Some(pack) = self.create_vanilla_pack(self.vanilla_pack().as_resources_supplier()) {
            output(pack);
        }
        let mut discovered = BTreeMap::new();
        for folder in self
            .vanilla_pack()
            .list_raw_paths(self.pack_type(), self.pack_dir())
        {
            let _ = FolderRepositorySource::discover_packs(
                &folder,
                self.detector(),
                |path, supplier| {
                    if let Some(name) = path.file_name() {
                        discovered.insert(
                            name.strip_suffix(".zip").unwrap_or(name).to_owned(),
                            supplier,
                        );
                    }
                },
            );
        }
        for (name, supplier) in discovered {
            if let Some(pack) = self.create_builtin_pack(&name, supplier, self.title(&name)) {
                output(pack);
            }
        }
    }
}

pub struct ServerPacksSource {
    vanilla: VanillaPackResources,
    directory: ResourceId,
    detector: PackDetector,
}

impl ServerPacksSource {
    pub fn vanilla_location() -> PackLocationInfo {
        PackLocationInfo {
            id: "vanilla".into(),
            title: json!({"translate": "dataPack.vanilla.name"}),
            source: PackSource::BuiltIn,
            known_pack_info: Some(KnownPack::vanilla("core")),
        }
    }

    pub fn create_vanilla_pack_source(
        mut builder: VanillaPackResourcesBuilder,
    ) -> VanillaPackResources {
        let pack = PackMetadataSection {
            description: json!({"translate": "dataPack.vanilla.description"}),
            supported_formats: PackType::ServerData.format().minor_range(),
        };
        let flags = FeatureFlagsMetadataSection {
            flags: BTreeSet::from(["minecraft:vanilla"
                .parse()
                .expect("valid vanilla identifier")]),
        };
        let mut metadata = ResourceMetadata::of(PackMetadataSection::SERVER_TYPE, pack);
        metadata.insert(FeatureFlagsMetadataSection::TYPE, flags);
        builder
            .expose_namespaces(["minecraft", "paper"])
            .set_metadata(metadata);
        builder.build(Self::vanilla_location())
    }

    pub fn new(vanilla: VanillaPackResources, detector: PackDetector) -> Self {
        Self {
            vanilla,
            directory: "minecraft:datapacks"
                .parse()
                .expect("valid bundled pack directory"),
            detector,
        }
    }

    pub fn create_pack_repository(self, datapacks: impl Into<PathBuf>) -> PackRepository {
        let folder = FolderRepositorySource::new(
            datapacks,
            PackType::ServerData,
            PackSource::World,
            self.detector.clone(),
        );
        PackRepository::new(vec![Arc::new(self), Arc::new(folder)])
    }

    pub fn create_vanilla_trusted_repository(
        builder: VanillaPackResourcesBuilder,
    ) -> PackRepository {
        PackRepository::new(vec![Arc::new(Self::new(
            Self::create_vanilla_pack_source(builder),
            PackDetector::new(|_| true),
        ))])
    }
}

impl BuiltInPackSource for ServerPacksSource {
    fn pack_type(&self) -> PackType {
        PackType::ServerData
    }
    fn vanilla_pack(&self) -> &VanillaPackResources {
        &self.vanilla
    }
    fn pack_dir(&self) -> &ResourceId {
        &self.directory
    }
    fn detector(&self) -> &PackDetector {
        &self.detector
    }

    fn create_vanilla_pack(&self, supplier: Arc<dyn ResourcesSupplier>) -> Option<Pack> {
        let config = PackSelectionConfig {
            required: false,
            default_position: Position::Bottom,
            fixed_position: false,
        };
        Pack::read_meta_and_create(Self::vanilla_location(), supplier, self.pack_type(), config)
            .ok()
            .flatten()
    }

    fn create_builtin_pack(
        &self,
        id: &str,
        supplier: Arc<dyn ResourcesSupplier>,
        title: Value,
    ) -> Option<Pack> {
        let paper = id == "paper";
        let location = PackLocationInfo {
            id: id.into(),
            title,
            source: if paper {
                PackSource::BuiltIn
            } else {
                PackSource::Feature
            },
            known_pack_info: (!paper).then(|| KnownPack::vanilla(id)),
        };
        let config = PackSelectionConfig {
            required: paper,
            default_position: Position::Top,
            fixed_position: paper,
        };
        Pack::read_meta_and_create(location, supplier, self.pack_type(), config)
            .ok()
            .flatten()
    }
}

impl RepositorySource for ServerPacksSource {
    fn load_packs(&self, output: &mut dyn FnMut(Pack)) {
        self.load_built_in_packs(output);
    }
}

type DiscoveryHook = dyn Fn(&mut BTreeMap<String, Pack>) + Send + Sync;

pub struct PackRepository {
    sources: Vec<Arc<dyn RepositorySource>>,
    available: BTreeMap<String, Pack>,
    selected: Vec<Pack>,
    discovery_hook: Option<Arc<DiscoveryHook>>,
}

impl PackRepository {
    pub fn new(sources: Vec<Arc<dyn RepositorySource>>) -> Self {
        let mut unique = Vec::new();
        for source in sources {
            if !unique.iter().any(|other| Arc::ptr_eq(other, &source)) {
                unique.push(source);
            }
        }
        Self {
            sources: unique,
            available: BTreeMap::new(),
            selected: Vec::new(),
            discovery_hook: None,
        }
    }

    pub fn set_discovery_hook(
        &mut self,
        hook: impl Fn(&mut BTreeMap<String, Pack>) + Send + Sync + 'static,
    ) {
        self.discovery_hook = Some(Arc::new(hook));
    }

    pub fn reload(&mut self, pending_reload: bool) {
        let names: Vec<_> = self
            .selected
            .iter()
            .map(|pack| pack.id().to_owned())
            .collect();
        let mut discovered = BTreeMap::new();
        for source in &self.sources {
            source.load_packs(&mut |pack| {
                discovered.insert(pack.id().into(), pack);
            });
        }
        if let Some(hook) = &self.discovery_hook {
            hook(&mut discovered);
        }
        self.available = discovered;
        self.set_selected(names.iter().map(String::as_str), pending_reload);
    }

    pub fn display_pack_list<'a>(packs: impl IntoIterator<Item = &'a Pack>) -> String {
        packs
            .into_iter()
            .map(|pack| {
                if pack.compatibility().is_compatible() {
                    pack.id().to_owned()
                } else {
                    format!("{} (incompatible)", pack.id())
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn set_selected<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        pending_reload: bool,
    ) {
        let ids: Vec<_> = ids.into_iter().collect();
        let mut selected: Vec<_> = ids
            .iter()
            .filter_map(|id| self.available.get(*id))
            .cloned()
            .collect();
        if pending_reload {
            for pack in self
                .available
                .values()
                .filter(|pack| pack.is_required() && !ids.contains(&pack.id()))
            {
                pack.default_position().insert(
                    &mut selected,
                    pack.clone(),
                    |item| item.selection_config,
                    false,
                );
            }
        }
        self.selected = selected;
    }

    pub fn is_able_to_clear_any_pack(&self) -> bool {
        !self.selected.is_empty()
    }
    pub fn add_pack(&mut self, id: &str) -> bool {
        let Some(pack) = self.available.get(id) else {
            return false;
        };
        if self.selected.contains(pack) {
            return false;
        }
        self.selected.push(pack.clone());
        true
    }
    pub fn remove_pack(&mut self, id: &str) -> bool {
        let Some(index) = self
            .available
            .get(id)
            .and_then(|pack| self.selected.iter().position(|selected| selected == pack))
        else {
            return false;
        };
        self.selected.remove(index);
        true
    }
    pub fn available_ids(&self) -> impl Iterator<Item = &str> {
        self.available.keys().map(String::as_str)
    }
    pub fn available_packs(&self) -> impl Iterator<Item = &Pack> {
        self.available.values()
    }
    pub fn selected_packs(&self) -> &[Pack] {
        &self.selected
    }
    pub fn selected_ids(&self) -> impl Iterator<Item = &str> {
        let mut seen = BTreeSet::new();
        self.selected
            .iter()
            .map(Pack::id)
            .filter(move |id| seen.insert(*id))
    }
    pub fn get_pack(&self, id: &str) -> Option<&Pack> {
        self.available.get(id)
    }
    pub fn is_available(&self, id: &str) -> bool {
        self.available.contains_key(id)
    }
    pub fn requested_feature_flags(&self) -> BTreeSet<ResourceId> {
        self.selected
            .iter()
            .flat_map(|pack| pack.requested_features().iter().cloned())
            .collect()
    }
    pub fn open_all_selected(&self) -> io::Result<Vec<PackHandle>> {
        let mut packs: Vec<PackHandle> = Vec::new();
        for pack in &self.selected {
            match pack.open() {
                Ok(layers) => packs.extend(layers),
                Err(error) => {
                    packs.iter().for_each(|pack| pack.close());
                    return Err(error);
                }
            }
        }
        Ok(packs)
    }
}
