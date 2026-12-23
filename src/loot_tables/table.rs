//! Loot tables, weighted pools, and the registries shared by an evaluation.

use super::{
    FloatProvider, IntProvider,
    codec::{Fields, holder, id, invalid, list, string},
    entries::LootPoolEntryContainer,
    functions::LootItemFunction,
    params::{LootContextParamSets, LootParams, ParamSet},
    predicates::{Condition, LootPredicates},
    validation::{Validatable, ValidationContext},
};
use crate::{
    components::{
        ComponentValueCodec, DataComponentGetter, DataComponentMap, DataComponentPatch,
        PatchedDataComponentMap,
    },
    loot_providers::{Evaluation, Holder, ProviderRegistry},
    nbt::{Compound, Tag},
    predicates::item::ItemView,
    random::RandomSource,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    io,
};

#[derive(Clone, Debug, PartialEq)]
pub struct LootStack {
    pub id: String,
    pub count: i32,
    pub components: DataComponentPatch,
}

impl LootStack {
    pub fn new(id: impl Into<String>, count: i32) -> Self {
        Self {
            id: id.into(),
            count,
            components: DataComponentPatch::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count <= 0 || self.id == "minecraft:air"
    }

    pub fn component<'a>(&'a self, prototype: &'a DataComponentMap, id: &str) -> Option<&'a Tag> {
        self.components.get(prototype, id)
    }

    pub fn effective_components(&self, prototype: DataComponentMap) -> PatchedDataComponentMap {
        PatchedDataComponentMap::from_patch(prototype, self.components.clone())
    }

    pub fn view<'a>(&'a self, components: &'a dyn DataComponentGetter) -> ItemView<'a> {
        ItemView {
            id: &self.id,
            count: self.count,
            components,
        }
    }

    pub fn max_stack_size(&self, prototype: &DataComponentMap) -> i32 {
        tag_int(self.component(prototype, "minecraft:max_stack_size"))
            .unwrap_or(64)
            .max(1)
    }

    pub fn from_nbt(fields: &Compound, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let Some(Tag::String(name)) = fields.get("id") else {
            return Err(invalid("missing item id"));
        };
        let id = id(&String::from_utf16(name.as_utf16()).map_err(invalid)?)?;
        codecs.validate_holder("minecraft:item", &id, false)?;
        let count = tag_int(fields.get("count")).unwrap_or(1);
        let components = match fields.get("components") {
            Some(Tag::Compound(patch)) => DataComponentPatch::from_nbt(patch, codecs)?,
            Some(_) => return Err(invalid("expected item component patch")),
            None => DataComponentPatch::default(),
        };
        Ok(Self {
            id,
            count,
            components,
        })
    }

    pub fn to_nbt(&self, codecs: &impl ComponentValueCodec) -> io::Result<Compound> {
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(self.id.as_str().into()));
        if self.count != 1 {
            fields.insert("count", Tag::Int(self.count));
        }
        if !self.components.is_empty() {
            fields.insert("components", Tag::Compound(self.components.to_nbt(codecs)?));
        }
        Ok(fields)
    }
}

pub(super) fn tag_int(value: Option<&Tag>) -> Option<i32> {
    match value? {
        Tag::Byte(value) => Some(i32::from(*value)),
        Tag::Short(value) => Some(i32::from(*value)),
        Tag::Int(value) => Some(*value),
        Tag::Long(value) => i32::try_from(*value).ok(),
        _ => None,
    }
}

#[derive(Clone, Default)]
pub struct LootRegistry {
    pub tables: BTreeMap<String, LootTable>,
    pub predicates: BTreeMap<String, Condition>,
    pub modifiers: BTreeMap<String, LootItemFunction>,
    pub providers: ProviderRegistry,
    /// Registry and tag entries in pack order.
    pub tags: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub potions: Vec<String>,
    pub enchantments: BTreeMap<String, super::enchanting::LootEnchantment>,
    pub enchantment_order: Vec<String>,
    pub slot_sources: BTreeMap<String, super::slots::SlotSource>,
}

impl LootRegistry {
    pub fn vanilla() -> io::Result<Self> {
        let mut registry = Self {
            providers: ProviderRegistry::vanilla(),
            ..Self::default()
        };
        LootPredicates::bootstrap(&mut registry)?;
        Ok(registry)
    }

    pub fn tag(&self, registry: &str, key: &str) -> Option<&[String]> {
        self.tags.get(registry)?.get(key).map(Vec::as_slice)
    }

    pub fn generate<R: RandomSource>(
        &self,
        name: &str,
        params: &LootParams<'_>,
        random: &mut R,
    ) -> io::Result<Vec<LootStack>> {
        let name = id(name)?;
        if !std::ptr::eq(self, params.registry) {
            return Err(invalid("loot parameters use a different registry"));
        }
        let mut session = Session::new(params, random);
        let mut result = Vec::new();
        session.named_table(&name, &mut |stack, state| {
            state.split(stack, &mut result);
            Ok(())
        })?;
        Ok(result)
    }
}

/// Persistent random streams owned by the server.
pub trait LootRandomStreams<R: RandomSource> {
    fn stream(&mut self, sequence: Option<&str>) -> &mut R;
}

#[derive(Clone, Debug)]
pub struct LootTable {
    pub(super) params: ParamSet,
    random_sequence: Option<String>,
    pools: Vec<LootPool>,
    modifier: Option<LootItemFunction>,
    definition: Value,
}

impl LootTable {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        // The table codec uses a lenient optional parameter-set field.
        let params = fields
            .0
            .get("type")
            .and_then(Value::as_str)
            .and_then(|v| LootContextParamSets::get(v).ok())
            .unwrap_or(LootContextParamSets::ALL_PARAMS);
        Ok(Self {
            params,
            random_sequence: fields.optional("random_sequence", |v| id(string(v)?))?,
            pools: fields
                .optional("pools", |v| list(v, |v| LootPool::from_json(v, codecs)))?
                .unwrap_or_default(),
            modifier: fields.optional("modifier", |v| LootItemFunction::from_json(v, codecs))?,
            definition: value.clone(),
        })
    }

    pub fn param_set(&self) -> ParamSet {
        self.params
    }

    pub fn random_sequence(&self) -> Option<&str> {
        self.random_sequence.as_deref()
    }

    pub fn pools(&self) -> &[LootPool] {
        &self.pools
    }

    /// With a nonzero seed Canvas uses a fresh legacy source. Otherwise select
    /// the persistent named stream or level stream through the caller's provider.
    pub fn generate_with_seed<R: RandomSource>(
        &self,
        params: &LootParams<'_>,
        seed: i64,
        streams: &mut impl LootRandomStreams<R>,
    ) -> io::Result<Vec<LootStack>> {
        if seed != 0 {
            return self.generate(params, &mut crate::random::LegacyRandomSource::new(seed));
        }
        self.generate(params, streams.stream(self.random_sequence()))
    }

    pub fn to_json(&self) -> &Value {
        &self.definition
    }

    pub fn generate<R: RandomSource>(
        &self,
        params: &LootParams<'_>,
        random: &mut R,
    ) -> io::Result<Vec<LootStack>> {
        let mut state = Session::new(params, random);
        let mut result = Vec::new();
        self.emit(&mut state, &mut |stack, state| {
            state.split(stack, &mut result);
            Ok(())
        })?;
        Ok(result)
    }

    pub(crate) fn generate_bounded<R: RandomSource>(
        &self,
        params: &LootParams<'_>,
        random: &mut R,
        limit: usize,
    ) -> io::Result<Vec<LootStack>> {
        let mut state = Session::new(params, random);
        state.remaining_rolls = Some(4096);
        let mut result = Vec::new();
        self.emit(&mut state, &mut |stack, state| {
            if !stack.is_empty() && state.params().world.item_enabled(&stack.id) {
                let size = stack.max_stack_size(&state.params().world.item_components(&stack.id));
                if (stack.count as usize).div_ceil(size as usize) > limit - result.len() {
                    return Err(invalid("Inline loot table produces too many stacks"));
                }
                state.split(stack, &mut result);
            }
            Ok(())
        })?;
        Ok(result)
    }

    pub(super) fn emit<'a, 'p, R: RandomSource>(
        &self,
        state: &mut Session<'a, 'p, R>,
        output: &mut Output<'_, 'a, 'p, R>,
    ) -> io::Result<()> {
        let identity = std::ptr::from_ref(self);
        if !state.active_tables.insert(identity) {
            return Ok(());
        }
        let result = self.pools.iter().try_for_each(|pool| {
            pool.emit(state, &mut |stack, state| {
                output(state.modify(self.modifier.as_ref(), stack)?, state)
            })
        });
        state.active_tables.remove(&identity);
        result
    }
}

#[derive(Clone, Debug)]
pub struct LootPool {
    pub entries: Vec<LootPoolEntryContainer>,
    pub condition: Option<Condition>,
    modifier: Option<LootItemFunction>,
    pub rolls: IntProvider,
    pub bonus_rolls: FloatProvider,
}

impl LootPool {
    fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        Ok(Self {
            entries: list(fields.required("entries")?, |v| {
                LootPoolEntryContainer::from_json(v, codecs)
            })?,
            condition: fields.optional("condition", |v| Condition::from_json(v, codecs))?,
            modifier: fields.optional("modifier", |v| LootItemFunction::from_json(v, codecs))?,
            rolls: Holder::from_json(fields.required("rolls")?, codecs)?,
            bonus_rolls: fields
                .optional("bonus_rolls", |v| Holder::from_json(v, codecs))?
                .unwrap_or_else(|| Holder::constant(0.0)),
        })
    }

    fn emit<'a, 'p, R: RandomSource>(
        &self,
        state: &mut Session<'a, 'p, R>,
        output: &mut Output<'_, 'a, 'p, R>,
    ) -> io::Result<()> {
        if !state.test(self.condition.as_ref()) {
            return Ok(());
        }
        let luck = state.params().luck;
        let alternative = state.params().world.use_alternative_luck_formula();
        let count = state
            .int(&self.rolls)?
            .wrapping_add((state.float(&self.bonus_rolls)? * luck).floor() as i32);
        if let Some(remaining) = &mut state.remaining_rolls {
            *remaining = remaining
                .checked_sub(count.max(0) as usize)
                .ok_or_else(|| invalid("Inline loot table exceeds the roll limit"))?;
        }
        for _ in 0..count {
            let mut entries = Vec::new();
            for entry in &self.entries {
                entry.expand(state, &mut entries);
            }
            let mut total_weight = 0i32;
            entries.retain(|entry| {
                let weight = entry.configured_weight(luck, alternative);
                total_weight = total_weight.wrapping_add(weight);
                weight > 0
            });
            let choice = match entries.as_slice() {
                [] => None,
                [entry] => Some(entry),
                _ if total_weight > 0 => {
                    let mut index = state.evaluation.random.next_bounded(total_weight);
                    entries.iter().find(|entry| {
                        index -= entry.configured_weight(luck, alternative);
                        index < 0
                    })
                }
                _ => None,
            };
            if let Some(entry) = choice {
                entry.emit(state, &mut |stack, state| {
                    output(state.modify(self.modifier.as_ref(), stack)?, state)
                })?;
            }
        }
        Ok(())
    }
}

pub(super) type Output<'f, 'a, 'p, R> =
    dyn FnMut(LootStack, &mut Session<'a, 'p, R>) -> io::Result<()> + 'f;

pub(super) struct Session<'a, 'p, R> {
    pub evaluation: Evaluation<'a, R, LootParams<'p>>,
    active_tables: HashSet<*const LootTable>,
    remaining_rolls: Option<usize>,
    pub active_modifiers: HashSet<String>,
}

impl<'a, 'p, R: RandomSource> Session<'a, 'p, R> {
    pub fn new(params: &'a LootParams<'p>, random: &'a mut R) -> Self {
        Self {
            evaluation: Evaluation::new(random, params, &params.registry.providers),
            active_tables: HashSet::new(),
            remaining_rolls: None,
            active_modifiers: HashSet::new(),
        }
    }

    pub fn params(&self) -> &'a LootParams<'p> {
        self.evaluation.context
    }
    pub fn test(&mut self, condition: Option<&Condition>) -> bool {
        condition.is_none_or(|v| v.matches(&mut self.evaluation))
    }
    pub fn int(&mut self, provider: &IntProvider) -> io::Result<i32> {
        provider.get(&mut self.evaluation).map_err(invalid)
    }
    pub fn float(&mut self, provider: &FloatProvider) -> io::Result<f32> {
        provider.get(&mut self.evaluation).map_err(invalid)
    }

    pub fn modify(
        &mut self,
        modifier: Option<&LootItemFunction>,
        stack: LootStack,
    ) -> io::Result<LootStack> {
        match modifier {
            Some(modifier) => modifier.apply_in(stack, self),
            None => Ok(stack),
        }
    }

    pub fn named_table(&mut self, id: &str, output: &mut Output<'_, 'a, 'p, R>) -> io::Result<()> {
        let Some(table) = self.params().registry.tables.get(id) else {
            return Ok(());
        };
        table.emit(self, output)
    }

    pub fn split(&self, stack: LootStack, output: &mut Vec<LootStack>) {
        if stack.is_empty() || !self.params().world.item_enabled(&stack.id) {
            return;
        }
        if !self.params().world.split_overstacked_loot() {
            output.push(stack);
            return;
        }
        let size = stack.max_stack_size(&self.params().world.item_components(&stack.id));
        let mut stack = stack;
        while stack.count > size {
            let mut part = stack.clone();
            part.count = size;
            stack.count -= size;
            output.push(part);
        }
        output.push(stack);
    }
}

impl Validatable for LootPool {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        ctx.field("entries", |ctx| ctx.list(&self.entries));
        ctx.field("condition", |ctx| {
            self.condition.as_ref().map(|v| v.validate(ctx))
        });
        ctx.field("modifier", |ctx| {
            self.modifier.as_ref().map(|v| v.validate(ctx))
        });
        ctx.field("rolls", |ctx| ctx.provider(&self.rolls));
        ctx.field("bonus_rolls", |ctx| ctx.provider(&self.bonus_rolls));
    }
}

impl Validatable for LootTable {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        ctx.field("pools", |ctx| ctx.list(&self.pools));
        ctx.field("modifier", |ctx| {
            self.modifier.as_ref().map(|v| v.validate(ctx))
        });
    }
}

#[derive(Clone, Debug)]
pub enum TableHolder {
    Reference(String),
    Inline(Box<LootTable>),
}

impl TableHolder {
    pub(super) fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        if value.is_string() {
            holder(value, "minecraft:loot_table", codecs).map(Self::Reference)
        } else {
            LootTable::from_json(value, codecs)
                .map(Box::new)
                .map(Self::Inline)
        }
    }

    pub(super) fn emit<'a, 'p, R: RandomSource>(
        &self,
        state: &mut Session<'a, 'p, R>,
        output: &mut Output<'_, 'a, 'p, R>,
    ) -> io::Result<()> {
        match self {
            Self::Reference(id) => state.named_table(id, output),
            Self::Inline(table) => table.emit(state, output),
        }
    }
}

impl Validatable for TableHolder {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        match self {
            Self::Reference(id) => ctx.table(id),
            Self::Inline(table) => table.validate(ctx),
        }
    }
}
