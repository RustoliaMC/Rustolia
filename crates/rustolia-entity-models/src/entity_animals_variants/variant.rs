//! Spawn selection and registry-backed variant references.

use super::{BlockPos, RandomSource, choose};
use std::cmp::{Ordering, Reverse};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum MoonPhase {
    #[default]
    Full,
    WaningGibbous,
    ThirdQuarter,
    WaningCrescent,
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
}

impl MoonPhase {
    pub const fn brightness(self) -> f64 {
        match self {
            Self::Full => 1.0,
            Self::WaningGibbous | Self::WaxingGibbous => 0.75,
            Self::ThirdQuarter | Self::FirstQuarter => 0.5,
            Self::WaningCrescent | Self::WaxingCrescent => 0.25,
            Self::New => 0.0,
        }
    }
}

/// Queries are evaluated at the spawn position. Structure containment uses an individual
/// piece's bounds, so a position within the overall structure bounds can still fail.
pub trait SpawnWorld {
    fn biome(&self, pos: BlockPos) -> &str;
    fn moon_phase(&self, block_center: [f64; 3]) -> MoonPhase;
    fn biome_in_tag(&self, biome: &str, tag: &str) -> bool;
    fn has_structure_piece(&self, pos: BlockPos, structures: &HolderSet<'_>) -> bool;
}

pub struct SpawnContext<'a> {
    pub pos: BlockPos,
    pub world: &'a dyn SpawnWorld,
    pub biome: &'a str,
}

impl<'a> SpawnContext<'a> {
    pub fn new(world: &'a dyn SpawnWorld, pos: BlockPos) -> Self {
        Self {
            pos,
            world,
            biome: world.biome(pos),
        }
    }
}

/// Tag names are stored without the leading `#` used by the data format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HolderSet<'a> {
    Direct(&'a [&'a str]),
    Tag(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiomeCheck<'a>(pub HolderSet<'a>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureCheck<'a>(pub HolderSet<'a>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonBrightnessCheck {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl MoonBrightnessCheck {
    pub const fn at_least(min: f64) -> Self {
        Self {
            min: Some(min),
            max: None,
        }
    }

    pub fn new(min: Option<f64>, max: Option<f64>) -> Option<Self> {
        if matches!(min.zip(max), Some((min, max)) if min > max) {
            return None;
        }
        Some(Self { min, max })
    }

    pub fn matches(self, brightness: f64) -> bool {
        self.min
            .is_none_or(|min| min.partial_cmp(&brightness) != Some(Ordering::Greater))
            && self
                .max
                .is_none_or(|max| max.partial_cmp(&brightness) != Some(Ordering::Less))
    }
}

pub trait SelectorCondition<C: ?Sized> {
    fn test(&self, context: &C) -> bool;
}

impl SelectorCondition<SpawnContext<'_>> for BiomeCheck<'_> {
    fn test(&self, context: &SpawnContext<'_>) -> bool {
        match self.0 {
            HolderSet::Direct(ids) => ids.contains(&context.biome),
            HolderSet::Tag(tag) => context.world.biome_in_tag(context.biome, tag),
        }
    }
}

impl SelectorCondition<SpawnContext<'_>> for StructureCheck<'_> {
    fn test(&self, context: &SpawnContext<'_>) -> bool {
        context.world.has_structure_piece(context.pos, &self.0)
    }
}

impl SelectorCondition<SpawnContext<'_>> for MoonBrightnessCheck {
    fn test(&self, context: &SpawnContext<'_>) -> bool {
        let center = context.pos.map(|axis| f64::from(axis) + 0.5);
        self.matches(context.world.moon_phase(center).brightness())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpawnCondition<'a> {
    Structure(StructureCheck<'a>),
    MoonBrightness(MoonBrightnessCheck),
    Biome(BiomeCheck<'a>),
}

impl SpawnCondition<'_> {
    pub const fn type_id(self) -> &'static str {
        match self {
            Self::Structure(_) => SpawnConditions::STRUCTURE,
            Self::MoonBrightness(_) => SpawnConditions::MOON_BRIGHTNESS,
            Self::Biome(_) => SpawnConditions::BIOME,
        }
    }
}

/// Fields of the three condition records after reading a pack's data format.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnConditionFields<'a> {
    pub biomes: Option<HolderSet<'a>>,
    pub structures: Option<HolderSet<'a>>,
    pub range: Option<MoonBrightnessCheck>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConditionDecodeError {
    UnknownType,
    MissingField(&'static str),
    InvertedMoonRange,
}

impl<'a> SpawnCondition<'a> {
    pub fn from_fields(
        type_id: &str,
        fields: SpawnConditionFields<'a>,
    ) -> Result<Self, ConditionDecodeError> {
        use ConditionDecodeError::{InvertedMoonRange, MissingField, UnknownType};
        match type_id {
            SpawnConditions::STRUCTURE | "structure" => fields
                .structures
                .map(|set| Self::Structure(StructureCheck(set)))
                .ok_or(MissingField("structures")),
            SpawnConditions::BIOME | "biome" => fields
                .biomes
                .map(|set| Self::Biome(BiomeCheck(set)))
                .ok_or(MissingField("biomes")),
            SpawnConditions::MOON_BRIGHTNESS | "moon_brightness" => {
                let range = fields.range.ok_or(MissingField("range"))?;
                MoonBrightnessCheck::new(range.min, range.max)
                    .map(Self::MoonBrightness)
                    .ok_or(InvertedMoonRange)
            }
            _ => Err(UnknownType),
        }
    }

    pub fn to_fields(self) -> (&'static str, SpawnConditionFields<'a>) {
        let mut fields = SpawnConditionFields::default();
        match self {
            Self::Structure(StructureCheck(set)) => fields.structures = Some(set),
            Self::Biome(BiomeCheck(set)) => fields.biomes = Some(set),
            Self::MoonBrightness(range) => fields.range = Some(range),
        }
        (self.type_id(), fields)
    }
}

impl SelectorCondition<SpawnContext<'_>> for SpawnCondition<'_> {
    fn test(&self, context: &SpawnContext<'_>) -> bool {
        match self {
            Self::Structure(condition) => condition.test(context),
            Self::MoonBrightness(condition) => condition.test(context),
            Self::Biome(condition) => condition.test(context),
        }
    }
}

pub struct SpawnConditions;

impl SpawnConditions {
    pub const STRUCTURE: &str = "minecraft:structure";
    pub const MOON_BRIGHTNESS: &str = "minecraft:moon_brightness";
    pub const BIOME: &str = "minecraft:biome";
    pub const IDS: [&str; 3] = [Self::STRUCTURE, Self::MOON_BRIGHTNESS, Self::BIOME];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selector<P> {
    pub priority: i32,
    pub condition: Option<P>,
}

impl<P> Selector<P> {
    pub const fn new(condition: P, priority: i32) -> Self {
        Self {
            priority,
            condition: Some(condition),
        }
    }

    pub const fn fallback(priority: i32) -> Self {
        Self {
            priority,
            condition: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnPrioritySelectors<'a>(pub &'a [Selector<SpawnCondition<'a>>]);

impl<'a> SpawnPrioritySelectors<'a> {
    pub const EMPTY: Self = Self(&[]);
    pub const FALLBACK: Self = Self(&[Selector::fallback(0)]);

    pub const fn single(selector: &'a Selector<SpawnCondition<'a>>) -> Self {
        Self(std::slice::from_ref(selector))
    }

    pub const fn fallback(priority: i32) -> [Selector<SpawnCondition<'a>>; 1] {
        [Selector::fallback(priority)]
    }
}

impl<'a> PriorityProvider<SpawnContext<'_>> for SpawnPrioritySelectors<'a> {
    type Condition = SpawnCondition<'a>;

    fn selectors(&self) -> &[Selector<Self::Condition>] {
        self.0
    }
}

/// Each winning selector contributes its entry to the draw, including multiple
/// equally ranked matches on a single entry. Ties preserve registry order.
pub trait PriorityProvider<C: ?Sized> {
    type Condition: SelectorCondition<C>;

    fn selectors(&self) -> &[Selector<Self::Condition>];

    fn select<'a>(entries: impl IntoIterator<Item = &'a Self>, context: &C) -> Vec<&'a Self>
    where
        Self: 'a + Sized,
    {
        let mut unpacked: Vec<_> = entries
            .into_iter()
            .flat_map(|entry| {
                entry
                    .selectors()
                    .iter()
                    .map(move |selector| (entry, selector))
            })
            .collect();
        unpacked.sort_by_key(|(_, selector)| Reverse(selector.priority));
        let mut selected = Vec::new();
        let mut highest = i32::MIN;
        for (entry, selector) in unpacked {
            if selector.priority < highest {
                break;
            }
            if selector
                .condition
                .as_ref()
                .is_none_or(|condition| condition.test(context))
            {
                highest = selector.priority;
                selected.push(entry);
            }
        }
        selected
    }

    fn pick<'a>(
        entries: impl IntoIterator<Item = &'a Self>,
        random: &mut impl RandomSource,
        context: &C,
    ) -> Option<&'a Self>
    where
        Self: 'a + Sized,
    {
        choose(&Self::select(entries, context), random).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceTexture<I = &'static str>(pub I);

impl<I: AsRef<str>> ResourceTexture<I> {
    pub fn texture_path(&self) -> String {
        let id = self.0.as_ref();
        let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
        format!("{namespace}:textures/{path}.png")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelAndTexture<T, I = &'static str> {
    pub model: T,
    pub asset: ResourceTexture<I>,
}

impl<T, I> ModelAndTexture<T, I> {
    pub fn from_fields(model: Option<T>, asset_id: I, default_model: T) -> Self {
        Self {
            model: model.unwrap_or(default_model),
            asset: ResourceTexture(asset_id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegistryEntry<T> {
    pub id: &'static str,
    pub value: T,
}

impl<T> RegistryEntry<T> {
    pub const fn new(id: &'static str, value: T) -> Self {
        Self { id, value }
    }
}

impl<C: ?Sized, T: PriorityProvider<C>> PriorityProvider<C> for RegistryEntry<T> {
    type Condition = T::Condition;

    fn selectors(&self) -> &[Selector<Self::Condition>] {
        self.value.selectors()
    }
}

pub struct VariantUtils;

impl VariantUtils {
    pub const TAG_VARIANT: &str = "variant";
    pub const TAG_SOUND_VARIANT: &str = "sound_variant";

    pub fn get_any<T>(registry: &[RegistryEntry<T>]) -> Option<&RegistryEntry<T>> {
        registry.first()
    }

    pub fn get_default_or_any<'a, T>(
        registry: &'a [RegistryEntry<T>],
        id: &str,
    ) -> Option<&'a RegistryEntry<T>> {
        Self::read_variant(registry, Some(id)).or_else(|| Self::get_any(registry))
    }

    /// Direct holders have no registry key and are omitted from saved data.
    pub fn write_variant<T>(entry: Option<&RegistryEntry<T>>) -> Option<&'static str> {
        entry.map(|entry| entry.id)
    }

    pub fn read_variant<'a, T>(
        registry: &'a [RegistryEntry<T>],
        saved: Option<&str>,
    ) -> Option<&'a RegistryEntry<T>> {
        let saved = saved?;
        let (namespace, path) = saved.split_once(':').unwrap_or(("minecraft", saved));
        registry
            .iter()
            .find(|entry| entry.id.split_once(':') == Some((namespace, path)))
    }

    pub fn select_variant_to_spawn<'a, T>(
        registry: &'a [RegistryEntry<T>],
        random: &mut impl RandomSource,
        context: &SpawnContext<'_>,
    ) -> Option<&'a RegistryEntry<T>>
    where
        T: for<'w> PriorityProvider<SpawnContext<'w>>,
    {
        PriorityProvider::pick(registry, random, context)
    }

    pub fn pick_random_sound_variant<'a, T>(
        registry: &'a [RegistryEntry<T>],
        random: &mut impl RandomSource,
    ) -> Option<&'a RegistryEntry<T>> {
        choose(registry, random)
    }
}
