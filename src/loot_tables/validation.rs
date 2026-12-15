//! Context usage, nested registry references, and path-aware diagnostics.

use super::{
    LootRegistry,
    params::{LootContextParamSets, LootContextParams, ParamSet},
};
use crate::loot_providers::{Holder, NumberProvider, validation::Validation};
use std::fmt::Display;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationProblem {
    pub path: String,
    pub message: String,
}

pub trait Validatable {
    fn validate(&self, context: &mut ValidationContext<'_>);
}

pub trait LootContextUser {
    fn referenced_context_params(&self) -> &[LootContextParams] {
        &[]
    }
    fn validate_context_usage(&self, context: &mut ValidationContext<'_>) {
        for &key in self.referenced_context_params() {
            context.require(key);
        }
    }
}

pub struct ValidationContextSource<'a> {
    pub registry: &'a LootRegistry,
}

impl<'a> ValidationContextSource<'a> {
    pub fn context(&self, params: ParamSet) -> ValidationContext<'a> {
        ValidationContext {
            registry: self.registry,
            params,
            path: String::new(),
            active: Vec::new(),
            problems: Vec::new(),
        }
    }
}

pub struct ValidationContext<'a> {
    registry: &'a LootRegistry,
    params: ParamSet,
    path: String,
    active: Vec<(&'static str, String)>,
    problems: Vec<ValidationProblem>,
}

impl ValidationContext<'_> {
    pub fn problems(&self) -> &[ValidationProblem] {
        &self.problems
    }
    pub fn report(&mut self, message: impl Display) {
        self.problems.push(ValidationProblem {
            path: self.path.clone(),
            message: message.to_string(),
        });
    }

    pub fn require(&mut self, key: LootContextParams) {
        if !self.params.allows(key) {
            self.report(format!(
                "parameter {} is not provided by {}",
                key.id(),
                self.params.id
            ));
        }
    }

    pub fn require_id(&mut self, name: &str) {
        let allowed = self
            .params
            .required
            .iter()
            .chain(self.params.optional)
            .any(|key| key.id().strip_prefix("minecraft:") == Some(name) || key.id() == name);
        if !allowed {
            self.report(format!(
                "parameter {name} is not provided by {}",
                self.params.id
            ));
        }
    }

    pub fn field<T>(&mut self, field: impl Display, visit: impl FnOnce(&mut Self) -> T) -> T {
        let previous = self.path.len();
        if previous > 0 {
            self.path.push('.');
        }
        self.path.push_str(&field.to_string());
        let result = visit(self);
        self.path.truncate(previous);
        result
    }

    pub fn list<T: Validatable>(&mut self, elements: &[T]) {
        for (index, element) in elements.iter().enumerate() {
            self.field(index, |ctx| element.validate(ctx));
        }
    }

    pub fn provider<P: NumberProvider>(&mut self, provider: &Holder<P>) {
        let allowed: Vec<_> = self
            .params
            .required
            .iter()
            .chain(self.params.optional)
            .filter_map(|key| key.id().strip_prefix("minecraft:"))
            .collect();
        let mut validation = Validation::new(&self.registry.providers);
        validation.allowed_parameters = Some(&allowed);
        validation.validate_condition =
            |condition, allowed| super::predicates::validate_provider_condition(condition, allowed);
        if let Err(error) = provider.validate(&mut validation) {
            self.report(error);
        }
    }

    fn reference(&mut self, registry: &'static str, id: &str, visit: impl FnOnce(&mut Self)) {
        let key = (registry, id.to_owned());
        self.field(format_args!("{{{registry}/{id}}}"), |ctx| {
            if ctx.active.contains(&key) {
                ctx.report(format!("recursive {registry} reference {id}"));
            } else {
                ctx.active.push(key);
                visit(ctx);
                ctx.active.pop();
            }
        });
    }

    pub(super) fn table(&mut self, id: &str) {
        self.reference("minecraft:loot_table", id, |ctx| {
            match ctx.registry.tables.get(id) {
                Some(table) => table.validate(ctx),
                None => ctx.report(format!("unknown loot table {id}")),
            }
        });
    }

    pub(super) fn predicate(&mut self, id: &str) {
        self.reference("minecraft:predicate", id, |ctx| {
            match ctx.registry.predicates.get(id) {
                Some(predicate) => predicate.validate(ctx),
                None => ctx.report(format!("unknown loot predicate {id}")),
            }
        });
    }

    pub(super) fn modifier(&mut self, id: &str) {
        self.reference("minecraft:item_modifier", id, |ctx| {
            match ctx.registry.modifiers.get(id) {
                Some(modifier) => modifier.validate(ctx),
                None => ctx.report(format!("unknown loot modifier {id}")),
            }
        });
    }

    pub(super) fn slot_source(&mut self, id: &str) {
        self.reference(super::slots::REGISTRY, id, |ctx| {
            match ctx.registry.slot_sources.get(id) {
                Some(source) => source.validate(ctx),
                None => ctx.report(format!("unknown slot source {id}")),
            }
        });
    }

    pub(super) fn tag(&mut self, registry: &str, tag: &str, visit: impl Fn(&mut Self, &str)) {
        match self.registry.tag(registry, tag) {
            Some(ids) => {
                for id in ids {
                    visit(self, id);
                }
            }
            None => self.report(format!("unknown {registry} tag {tag}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LootDataType {
    Predicate,
    Modifier,
    SlotSource,
    Table,
    FloatProvider,
    IntProvider,
}

impl LootDataType {
    pub const VALUES: &[Self] = &[
        Self::Predicate,
        Self::Modifier,
        Self::SlotSource,
        Self::Table,
        Self::FloatProvider,
        Self::IntProvider,
    ];

    pub const fn registry(self) -> &'static str {
        match self {
            Self::Predicate => "minecraft:predicate",
            Self::Modifier => "minecraft:item_modifier",
            Self::SlotSource => "minecraft:slot_source",
            Self::Table => "minecraft:loot_table",
            Self::FloatProvider => "minecraft:context_float_provider",
            Self::IntProvider => "minecraft:context_int_provider",
        }
    }

    pub fn run_validation(
        self,
        source: &ValidationContextSource<'_>,
        id: &str,
    ) -> Vec<ValidationProblem> {
        let registry = source.registry;
        let params = match self {
            Self::Table => registry.tables.get(id).map(|table| table.params),
            _ => None,
        }
        .unwrap_or(LootContextParamSets::ALL_PARAMS);
        let mut ctx = source.context(params);
        match self {
            Self::Predicate => ctx.predicate(id),
            Self::Modifier => ctx.modifier(id),
            Self::Table => ctx.table(id),
            Self::SlotSource => ctx.slot_source(id),
            Self::FloatProvider => ctx.field(id, |ctx| {
                ctx.provider(
                    &Holder::<crate::loot_providers::ContextFloatProvider>::Reference(
                        id.to_owned(),
                    ),
                )
            }),
            Self::IntProvider => ctx.field(id, |ctx| {
                ctx.provider(
                    &Holder::<crate::loot_providers::ContextIntProvider>::Reference(id.to_owned()),
                )
            }),
        }
        ctx.problems
    }
}
