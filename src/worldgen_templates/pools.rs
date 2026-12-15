//! Structure pool element data and list element composition.

use std::io;

use crate::{
    nbt::{Compound, Tag},
    packs::ResourceId,
    phys::BlockPos,
    random::RandomSource,
};

use super::{
    codec::*,
    processors::{
        Heightmap, LiquidSettings, ProcessorListHolder, StructureProcessor, StructureProcessorList,
    },
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DimensionPadding {
    pub bottom: i32,
    pub top: i32,
}

impl DimensionPadding {
    pub const ZERO: Self = Self::uniform(0);

    pub const fn uniform(padding: i32) -> Self {
        Self {
            bottom: padding,
            top: padding,
        }
    }

    pub const fn has_equal_top_and_bottom(self) -> bool {
        self.top == self.bottom
    }
}

impl TemplateCodec for DimensionPadding {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        if let Tag::Compound(map) = tag {
            let read = |name| {
                optional(map, name, |tag| nonnegative(int(tag)?))
                    .unwrap_or_default()
                    .unwrap_or_default()
            };
            Ok(Self {
                bottom: read("bottom"),
                top: read("top"),
            })
        } else {
            Ok(Self::uniform(nonnegative(int(tag)?)?))
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        nonnegative(self.bottom)?;
        nonnegative(self.top)?;
        if self.has_equal_top_and_bottom() {
            return Ok(Tag::Int(self.bottom));
        }
        let mut map = Compound::new();
        if self.bottom != 0 {
            map.insert("bottom", Tag::Int(self.bottom));
        }
        if self.top != 0 {
            map.insert("top", Tag::Int(self.top));
        }
        Ok(Tag::Compound(map))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Projection {
    TerrainMatching,
    Rigid,
}

impl Projection {
    pub fn processors(self) -> StructureProcessorList {
        StructureProcessorList(match self {
            Self::TerrainMatching => vec![StructureProcessor::Gravity {
                heightmap: Heightmap::WorldSurfaceWg,
                offset: -1,
            }],
            Self::Rigid => vec![],
        })
    }
}

impl TemplateCodec for Projection {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        match text(tag)?.as_str() {
            "terrain_matching" => Ok(Self::TerrainMatching),
            "rigid" => Ok(Self::Rigid),
            name => Err(invalid(format!("unknown pool projection {name}"))),
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        Ok(string(match self {
            Self::TerrainMatching => "terrain_matching",
            Self::Rigid => "rigid",
        }))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct JigsawJunction {
    pub source_x: i32,
    pub source_ground_y: i32,
    pub source_z: i32,
    pub delta_y: i32,
    pub dest_projection: Option<Projection>,
}

impl PartialEq for JigsawJunction {
    fn eq(&self, other: &Self) -> bool {
        self.source_x == other.source_x
            && self.source_z == other.source_z
            && self.delta_y == other.delta_y
            && self.dest_projection == other.dest_projection
    }
}

impl Eq for JigsawJunction {}

impl TemplateCodec for JigsawJunction {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        let read = |name| {
            optional(map, name, int)
                .unwrap_or_default()
                .unwrap_or_default()
        };
        Ok(Self {
            source_x: read("source_x"),
            source_ground_y: read("source_ground_y"),
            source_z: read("source_z"),
            delta_y: read("delta_y"),
            dest_projection: optional(map, "dest_proj", Projection::from_nbt).unwrap_or_default(),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let projection = self
            .dest_projection
            .ok_or_else(|| invalid("jigsaw junction is missing its destination projection"))?;
        Ok(record([
            ("source_x", Tag::Int(self.source_x)),
            ("source_ground_y", Tag::Int(self.source_ground_y)),
            ("source_z", Tag::Int(self.source_z)),
            ("delta_y", Tag::Int(self.delta_y)),
            ("dest_proj", projection.to_nbt()?),
        ]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructurePoolElementType {
    Single,
    List,
    Feature,
    Empty,
    LegacySingle,
}

impl StructurePoolElementType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Single => "single_pool_element",
            Self::List => "list_pool_element",
            Self::Feature => "feature_pool_element",
            Self::Empty => "empty_pool_element",
            Self::LegacySingle => "legacy_single_pool_element",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SinglePoolElement {
    pub location: ResourceId,
    pub processors: ProcessorListHolder,
    pub projection: Projection,
    pub override_liquid_settings: Option<LiquidSettings>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacedFeatureHolder {
    Reference(ResourceId),
    Direct(Compound),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListPoolElement {
    elements: Vec<StructurePoolElement>,
    projection: Projection,
}

impl ListPoolElement {
    pub fn new(
        mut elements: Vec<StructurePoolElement>,
        projection: Projection,
    ) -> io::Result<Self> {
        if elements.is_empty() {
            return Err(invalid("pool element list must not be empty"));
        }
        for element in &mut elements {
            element.set_projection(projection);
        }
        Ok(Self {
            elements,
            projection,
        })
    }

    pub fn elements(&self) -> &[StructurePoolElement] {
        &self.elements
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StructurePoolElement {
    Empty(EmptyPoolElement),
    List(ListPoolElement),
    Single(SinglePoolElement),
    LegacySingle(SinglePoolElement),
    Feature {
        feature: PlacedFeatureHolder,
        projection: Projection,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmptyPoolElement {
    projection: Projection,
}

impl EmptyPoolElement {
    pub const INSTANCE: Self = Self {
        projection: Projection::TerrainMatching,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PoolBounds {
    pub min: BlockPos,
    pub max: BlockPos,
}

impl PoolBounds {
    fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PoolPlacement {
    pub pos: BlockPos,
    pub reference_pos: BlockPos,
    pub rotation: Rotation,
    pub chunk_bounds: PoolBounds,
    pub liquid_settings: LiquidSettings,
    pub keep_jigsaws: bool,
}

/// Resolves and places single templates and features using the host's
/// structure manager and chunk generator.
pub trait PoolElementContext {
    type Jigsaw;

    fn size(&self, element: &SinglePoolElement, rotation: Rotation) -> io::Result<BlockPos>;
    fn shuffled_jigsaws(
        &self,
        element: &StructurePoolElement,
        pos: BlockPos,
        rotation: Rotation,
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<Self::Jigsaw>>;
    fn bounds(
        &self,
        element: &SinglePoolElement,
        pos: BlockPos,
        rotation: Rotation,
    ) -> io::Result<PoolBounds>;
    fn place(
        &mut self,
        element: &StructurePoolElement,
        placement: PoolPlacement,
        random: &mut impl RandomSource,
    ) -> io::Result<bool>;
}

impl StructurePoolElement {
    pub const fn empty() -> Self {
        Self::Empty(EmptyPoolElement::INSTANCE)
    }

    pub fn single(location: ResourceId, projection: Projection) -> Self {
        Self::Single(SinglePoolElement {
            location,
            projection,
            processors: ProcessorListHolder::Direct(StructureProcessorList::default()),
            override_liquid_settings: None,
        })
    }

    pub const fn kind(&self) -> StructurePoolElementType {
        match self {
            Self::Empty(_) => StructurePoolElementType::Empty,
            Self::List(_) => StructurePoolElementType::List,
            Self::Single(_) => StructurePoolElementType::Single,
            Self::LegacySingle(_) => StructurePoolElementType::LegacySingle,
            Self::Feature { .. } => StructurePoolElementType::Feature,
        }
    }

    pub const fn projection(&self) -> Projection {
        match self {
            Self::Empty(element) => element.projection,
            Self::Feature { projection, .. } => *projection,
            Self::List(element) => element.projection,
            Self::Single(element) | Self::LegacySingle(element) => element.projection,
        }
    }

    pub fn set_projection(&mut self, projection: Projection) {
        match self {
            Self::Empty(element) => element.projection = projection,
            Self::Feature {
                projection: current,
                ..
            } => *current = projection,
            Self::Single(element) | Self::LegacySingle(element) => element.projection = projection,
            Self::List(element) => {
                element.projection = projection;
                for child in &mut element.elements {
                    child.set_projection(projection);
                }
            }
        }
    }

    pub const fn ground_level_delta(&self) -> i32 {
        1
    }

    pub fn size(
        &self,
        context: &impl PoolElementContext,
        rotation: Rotation,
    ) -> io::Result<BlockPos> {
        match self {
            Self::Empty(_) | Self::Feature { .. } => Ok([0; 3]),
            Self::Single(element) | Self::LegacySingle(element) => context.size(element, rotation),
            Self::List(list) => list.elements.iter().try_fold([0; 3], |max, child| {
                let size = child.size(context, rotation)?;
                Ok(std::array::from_fn(|i| max[i].max(size[i])))
            }),
        }
    }

    pub fn shuffled_jigsaws<C: PoolElementContext>(
        &self,
        context: &C,
        pos: BlockPos,
        rotation: Rotation,
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<C::Jigsaw>> {
        match self {
            Self::Empty(_) => Ok(Vec::new()),
            Self::List(list) => list.elements[0].shuffled_jigsaws(context, pos, rotation, random),
            _ => context.shuffled_jigsaws(self, pos, rotation, random),
        }
    }

    pub fn bounds(
        &self,
        context: &impl PoolElementContext,
        pos: BlockPos,
        rotation: Rotation,
    ) -> io::Result<PoolBounds> {
        match self {
            Self::Empty(_) => Err(invalid("empty pool element has no bounding box")),
            Self::Feature { .. } => Ok(PoolBounds { min: pos, max: pos }),
            Self::Single(element) | Self::LegacySingle(element) => {
                context.bounds(element, pos, rotation)
            }
            Self::List(list) => {
                let mut bounds = list
                    .elements
                    .iter()
                    .filter(|element| !matches!(element, Self::Empty(_)));
                let first = bounds
                    .next()
                    .ok_or_else(|| invalid("list pool element has no bounding box"))?;
                bounds.try_fold(first.bounds(context, pos, rotation)?, |total, element| {
                    Ok(total.union(element.bounds(context, pos, rotation)?))
                })
            }
        }
    }

    pub fn place(
        &self,
        context: &mut impl PoolElementContext,
        placement: PoolPlacement,
        random: &mut impl RandomSource,
    ) -> io::Result<bool> {
        match self {
            Self::Empty(_) => Ok(true),
            Self::List(list) => {
                for element in &list.elements {
                    if !element.place(context, placement, random)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => context.place(self, placement, random),
        }
    }
}

impl TemplateCodec for StructurePoolElement {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        let projection = || Projection::from_nbt(field(map, "projection")?);
        let kind = vanilla_dispatch(map, "element_type")?;
        Ok(match kind.as_str() {
            "empty_pool_element" => Self::empty(),
            "list_pool_element" => Self::List(ListPoolElement::new(
                list(field(map, "elements")?, Self::from_nbt)?,
                projection()?,
            )?),
            "single_pool_element" | "legacy_single_pool_element" => {
                let value = SinglePoolElement {
                    location: id(field(map, "location")?)?,
                    processors: ProcessorListHolder::from_nbt(field(map, "processors")?)?,
                    projection: projection()?,
                    override_liquid_settings: optional(
                        map,
                        "override_liquid_settings",
                        LiquidSettings::from_nbt,
                    )?,
                };
                if kind == "single_pool_element" {
                    Self::Single(value)
                } else {
                    Self::LegacySingle(value)
                }
            }
            "feature_pool_element" => {
                let feature = match field(map, "feature")? {
                    Tag::Compound(value) => {
                        field(value, "feature")?;
                        list(field(value, "placement")?, |tag| object(tag).map(|_| ()))?;
                        PlacedFeatureHolder::Direct(value.clone())
                    }
                    tag => PlacedFeatureHolder::Reference(id(tag)?),
                };
                Self::Feature {
                    feature,
                    projection: projection()?,
                }
            }
            name => return Err(invalid(format!("unknown structure pool element {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map = tagged("element_type", self.kind().name());
        if !matches!(self, Self::Empty(_)) {
            map.insert("projection", self.projection().to_nbt()?);
        }
        match self {
            Self::Empty(_) => {}
            Self::List(list) => {
                map.insert("elements", list_tag(&list.elements, Self::to_nbt)?);
            }
            Self::Single(value) | Self::LegacySingle(value) => {
                map.insert("location", id_tag(&value.location));
                map.insert("processors", value.processors.to_nbt()?);
                if let Some(settings) = value.override_liquid_settings {
                    map.insert("override_liquid_settings", settings.to_nbt()?);
                }
            }
            Self::Feature { feature, .. } => {
                map.insert(
                    "feature",
                    match feature {
                        PlacedFeatureHolder::Reference(value) => id_tag(value),
                        PlacedFeatureHolder::Direct(value) => Tag::Compound(value.clone()),
                    },
                );
            }
        }
        Ok(Tag::Compound(map))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TemplatePoolHolder {
    Reference(ResourceId),
    Direct(Box<StructureTemplatePool>),
}

impl TemplateCodec for TemplatePoolHolder {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        if matches!(tag, Tag::String(_)) {
            Ok(Self::Reference(id(tag)?))
        } else {
            Ok(Self::Direct(Box::new(StructureTemplatePool::from_nbt(
                tag,
            )?)))
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        match self {
            Self::Reference(value) => Ok(id_tag(value)),
            Self::Direct(value) => value.to_nbt(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeightedPoolElement {
    pub element: StructurePoolElement,
    weight: i32,
}

impl WeightedPoolElement {
    pub fn new(element: StructurePoolElement, weight: i32) -> io::Result<Self> {
        if !(1..=150).contains(&weight) {
            return Err(invalid("template pool weight must lie within [1, 150]"));
        }
        Ok(Self { element, weight })
    }

    pub const fn weight(&self) -> i32 {
        self.weight
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureTemplatePool {
    pub fallback: TemplatePoolHolder,
    pub elements: Vec<WeightedPoolElement>,
}

impl TemplateCodec for StructureTemplatePool {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        Ok(Self {
            fallback: TemplatePoolHolder::from_nbt(field(map, "fallback")?)?,
            elements: list(field(map, "elements")?, |entry| {
                let entry = object(entry)?;
                WeightedPoolElement::new(
                    StructurePoolElement::from_nbt(field(entry, "element")?)?,
                    int(field(entry, "weight")?)?,
                )
            })?,
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let elements = list_tag(&self.elements, |entry| {
            Ok(record([
                ("element", entry.element.to_nbt()?),
                ("weight", Tag::Int(entry.weight)),
            ]))
        })?;
        Ok(record([
            ("fallback", self.fallback.to_nbt()?),
            ("elements", elements),
        ]))
    }
}
