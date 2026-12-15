//! Registry tag generation and validation. Vanilla providers use Canvas 26.3 definitions.

use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::LazyLock,
};

use super::{
    CachedOutput, DataProvider, Identifier, PackOutput, invalid, output::save_json, vanilla,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TagEntry {
    pub id: Identifier,
    pub is_tag: bool,
    pub required: bool,
}

impl TagEntry {
    fn name(&self) -> String {
        if self.is_tag {
            format!("#{}", self.id)
        } else {
            self.id.to_string()
        }
    }

    pub fn encode(&self) -> Value {
        if self.required {
            json!(self.name())
        } else {
            json!({"id": self.name(), "required": false})
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TagAppender {
    pub values: Vec<TagEntry>,
    pub replace: bool,
}

impl TagAppender {
    pub fn add(&mut self, id: Identifier) -> &mut Self {
        self.push(id, false, true)
    }
    pub fn add_optional(&mut self, id: Identifier) -> &mut Self {
        self.push(id, false, false)
    }
    pub fn add_tag(&mut self, id: Identifier) -> &mut Self {
        self.push(id, true, true)
    }
    pub fn add_optional_tag(&mut self, id: Identifier) -> &mut Self {
        self.push(id, true, false)
    }

    fn push(&mut self, id: Identifier, is_tag: bool, required: bool) -> &mut Self {
        self.values.push(TagEntry {
            id,
            is_tag,
            required,
        });
        self
    }

    pub fn add_all(&mut self, ids: impl IntoIterator<Item = Identifier>) -> &mut Self {
        for id in ids {
            self.add(id);
        }
        self
    }

    pub fn set_replace(&mut self, replace: bool) -> &mut Self {
        self.replace = replace;
        self
    }

    pub fn encode(&self) -> Value {
        let mut value =
            json!({"values": self.values.iter().map(TagEntry::encode).collect::<Vec<_>>()});
        if self.replace {
            value["replace"] = json!(true);
        }
        value
    }

    pub fn decode(value: &Value) -> io::Result<Self> {
        let mut appender = Self::default();
        if let Some(replace) = value.get("replace") {
            appender.replace = replace
                .as_bool()
                .ok_or_else(|| invalid("invalid tag replace flag"))?;
        }
        for entry in value
            .get("values")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("tag requires a values array"))?
        {
            let (name, required) = match entry {
                Value::String(s) => (s.as_str(), true),
                Value::Object(_) => (
                    entry
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid("tag entry requires an id"))?,
                    match entry.get("required") {
                        Some(required) => required
                            .as_bool()
                            .ok_or_else(|| invalid("invalid tag entry required flag"))?,
                        None => true,
                    },
                ),
                _ => return Err(invalid("invalid tag entry")),
            };
            let (id, is_tag) = name
                .strip_prefix('#')
                .map_or((name, false), |id| (id, true));
            appender.push(Identifier::parse(id)?, is_tag, required);
        }
        Ok(appender)
    }
}

pub struct TagsProvider {
    registry: Identifier,
    name: String,
    pub elements: BTreeSet<Identifier>,
    pub parent_tags: BTreeSet<Identifier>,
    pub tags: BTreeMap<Identifier, TagAppender>,
}

pub type KeyTagProvider = TagsProvider;

/// Append holders by extracting their intrinsic registry keys.
pub struct IntrinsicHolderTagsProvider<F> {
    pub tags: TagsProvider,
    pub key: F,
}

impl<F> IntrinsicHolderTagsProvider<F> {
    pub fn add<'a, T: 'a>(&mut self, id: Identifier, values: impl IntoIterator<Item = &'a T>)
    where
        F: Fn(&T) -> Identifier,
    {
        self.tags.tag(id).add_all(values.into_iter().map(&self.key));
    }
}

impl<F> DataProvider for IntrinsicHolderTagsProvider<F> {
    fn name(&self) -> &str {
        self.tags.name()
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        self.tags.run(output, cache)
    }
}

impl TagsProvider {
    pub fn new(registry: Identifier, elements: impl IntoIterator<Item = Identifier>) -> Self {
        Self {
            name: format!("Tags for {registry}"),
            registry,
            elements: elements.into_iter().collect(),
            parent_tags: BTreeSet::new(),
            tags: BTreeMap::new(),
        }
    }

    pub fn tag(&mut self, id: Identifier) -> &mut TagAppender {
        self.tags.entry(id).or_default()
    }

    pub fn validate(&self) -> io::Result<()> {
        for (id, tag) in &self.tags {
            let unresolved: Vec<_> = tag
                .values
                .iter()
                .filter(|entry| {
                    entry.required
                        && if entry.is_tag {
                            !self.tags.contains_key(&entry.id)
                                && !self.parent_tags.contains(&entry.id)
                        } else {
                            !self.elements.contains(&entry.id)
                        }
                })
                .map(TagEntry::name)
                .collect();
            if !unresolved.is_empty() {
                return Err(invalid(format!(
                    "cannot define tag {id}, missing {}",
                    unresolved.join(", ")
                )));
            }
        }
        Ok(())
    }
}

impl DataProvider for TagsProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        self.validate()?;
        let path = output.registry_tags(&self.registry)?;
        for (id, appender) in &self.tags {
            save_json(cache, &path.json(id), &appender.encode())?;
        }
        Ok(())
    }
}

/// Selects the block or item key of a paired registry reference.
#[derive(Clone, Copy)]
pub enum BlockItemSide {
    Block,
    Item,
}

pub struct BlockItemId {
    pub block: Identifier,
    pub item: Identifier,
}

impl BlockItemSide {
    fn select(self, pair: BlockItemId) -> Identifier {
        match self {
            Self::Block => pair.block,
            Self::Item => pair.item,
        }
    }
}

pub struct BlockItemTagAppender<'a> {
    pub side: BlockItemSide,
    pub appender: &'a mut TagAppender,
}

impl BlockItemTagAppender<'_> {
    pub fn add_all(&mut self, pairs: impl IntoIterator<Item = BlockItemId>) -> &mut Self {
        self.appender
            .add_all(pairs.into_iter().map(|pair| self.side.select(pair)));
        self
    }

    pub fn add_tag(&mut self, pair: BlockItemId) -> &mut Self {
        self.appender.add_tag(self.side.select(pair));
        self
    }
}

pub struct BlockItemTagsProvider<'a> {
    pub side: BlockItemSide,
    pub provider: &'a mut TagsProvider,
}

impl BlockItemTagsProvider<'_> {
    pub fn tag(&mut self, pair: BlockItemId) -> BlockItemTagAppender<'_> {
        BlockItemTagAppender {
            side: self.side,
            appender: self.provider.tag(self.side.select(pair)),
        }
    }
}

macro_rules! providers {
    ($($ty:ident => $pack:literal, $registry:literal);+ $(;)?) => {
        $(
            pub struct $ty;
            impl DataProvider for $ty {
                fn name(&self) -> &str { concat!("Tags for minecraft:", $registry) }
                fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
                    vanilla::write_files(&vanilla::TAGS[concat!($pack, "/Tags for minecraft:", $registry)], output, cache, |_| true)
                }
            }
        )+
    };
}

providers! {
    BannerPatternTagsProvider => "vanilla", "banner_pattern";
    BiomeTagsProvider => "vanilla", "worldgen/biome";
    DamageTypeTagsProvider => "vanilla", "damage_type";
    DialogTagsProvider => "vanilla", "dialog";
    EntityTypeTagsProvider => "vanilla", "entity_type";
    FeatureTagsProvider => "vanilla", "worldgen/feature";
    FlatLevelGeneratorPresetTagsProvider => "vanilla", "worldgen/flat_level_generator_preset";
    FluidTagsProvider => "vanilla", "fluid";
    GameEventTagsProvider => "vanilla", "game_event";
    InstrumentTagsProvider => "vanilla", "instrument";
    PaintingVariantTagsProvider => "vanilla", "painting_variant";
    PoiTypeTagsProvider => "vanilla", "point_of_interest_type";
    PotionTagsProvider => "vanilla", "potion";
    StructureTagsProvider => "vanilla", "worldgen/structure";
    TimelineTagsProvider => "vanilla", "timeline";
    TradeRebalanceEnchantmentTagsProvider => "trade_rebalance", "enchantment";
    TradeRebalanceTradeTagsProvider => "trade_rebalance", "villager_trade";
    VanillaBlockTagsProvider => "vanilla", "block";
    VanillaEnchantmentTagsProvider => "vanilla", "enchantment";
    VanillaItemTagsProvider => "vanilla", "item";
    VillagerTradesTagsProvider => "vanilla", "villager_trade";
    WorldPresetTagsProvider => "vanilla", "worldgen/world_preset";
}

pub struct VanillaBlockItemTagsProvider;

impl VanillaBlockItemTagsProvider {
    pub fn blocks() -> VanillaBlockTagsProvider {
        VanillaBlockTagsProvider
    }
    pub fn items() -> VanillaItemTagsProvider {
        VanillaItemTagsProvider
    }

    /// Apply the common vanilla definitions to a block or item provider.
    pub fn populate(output: &mut BlockItemTagsProvider<'_>) -> io::Result<()> {
        #[derive(Deserialize)]
        struct Pair {
            block: String,
            item: String,
            tag: bool,
        }
        #[derive(Deserialize)]
        struct Definition {
            item: String,
            values: Vec<Pair>,
        }
        static DEFINITIONS: LazyLock<BTreeMap<String, Definition>> = LazyLock::new(|| {
            serde_json::from_reader(GzDecoder::new(
                include_bytes!("data/shared_tags.json.gz").as_slice(),
            ))
            .expect("valid Canvas shared block and item tags")
        });
        for (block, definition) in DEFINITIONS.iter() {
            let mut appender = output.tag(BlockItemId {
                block: Identifier::parse(block)?,
                item: Identifier::parse(&definition.item)?,
            });
            for entry in &definition.values {
                let pair = BlockItemId {
                    block: Identifier::parse(&entry.block)?,
                    item: Identifier::parse(&entry.item)?,
                };
                if entry.tag {
                    appender.add_tag(pair);
                } else {
                    appender.add_all([pair]);
                }
            }
        }
        Ok(())
    }
}

pub struct EnchantmentTagsProvider(pub TagsProvider);

impl EnchantmentTagsProvider {
    pub fn new(enchantments: impl IntoIterator<Item = Identifier>) -> Self {
        Self(TagsProvider::new(
            Identifier::parse("enchantment").expect("valid enchantment registry id"),
            enchantments,
        ))
    }

    pub fn tooltip_order(&mut self, order: Vec<Identifier>) -> io::Result<()> {
        let provided = BTreeSet::from_iter(order.iter().cloned());
        if provided.len() != order.len() || provided != self.0.elements {
            return Err(invalid(
                "tooltip order must list each enchantment exactly once",
            ));
        }
        self.0
            .tag(Identifier::parse("tooltip_order")?)
            .add_all(order);
        Ok(())
    }
}

impl DataProvider for EnchantmentTagsProvider {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        self.0.run(output, cache)
    }
}

pub(crate) fn register(pack: &mut super::PackGenerator<'_>) -> io::Result<()> {
    pack.add_provider(VanillaBlockItemTagsProvider::blocks())?;
    pack.add_provider(VanillaBlockItemTagsProvider::items())?;
    pack.add_provider(BiomeTagsProvider)?;
    pack.add_provider(BannerPatternTagsProvider)?;
    pack.add_provider(StructureTagsProvider)?;
    pack.add_provider(DamageTypeTagsProvider)?;
    pack.add_provider(DialogTagsProvider)?;
    pack.add_provider(EntityTypeTagsProvider)?;
    pack.add_provider(FlatLevelGeneratorPresetTagsProvider)?;
    pack.add_provider(FluidTagsProvider)?;
    pack.add_provider(GameEventTagsProvider)?;
    pack.add_provider(InstrumentTagsProvider)?;
    pack.add_provider(PaintingVariantTagsProvider)?;
    pack.add_provider(PoiTypeTagsProvider)?;
    pack.add_provider(WorldPresetTagsProvider)?;
    pack.add_provider(VanillaEnchantmentTagsProvider)?;
    pack.add_provider(TimelineTagsProvider)?;
    pack.add_provider(PotionTagsProvider)?;
    pack.add_provider(VillagerTradesTagsProvider)?;
    pack.add_provider(FeatureTagsProvider)
}
