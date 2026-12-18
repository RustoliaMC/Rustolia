//! Immutable defaults for an entity's attributes.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modifier {
    pub amount: f64,
    pub operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttributeDefinition<'a> {
    pub id: &'a str,
    pub default_value: f64,
    pub bounds: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeInstance {
    pub base_value: f64,
    pub modifiers: BTreeMap<String, Modifier>,
    /// Optional inclusive bounds for a ranged attribute.
    pub bounds: Option<(f64, f64)>,
}

impl AttributeInstance {
    pub fn new(base_value: f64) -> Self {
        Self {
            base_value,
            modifiers: BTreeMap::new(),
            bounds: None,
        }
    }

    pub fn value(&self) -> f64 {
        let base = self
            .modifiers
            .values()
            .filter(|m| m.operation == Operation::AddValue)
            .fold(self.base_value, |value, m| value + m.amount);
        let value = self
            .modifiers
            .values()
            .filter(|m| m.operation == Operation::AddMultipliedBase)
            .fold(base, |value, m| value + base * m.amount);
        let value = self
            .modifiers
            .values()
            .filter(|m| m.operation == Operation::AddMultipliedTotal)
            .fold(value, |value, m| value * (1.0 + m.amount));
        match self.bounds {
            Some((min, max)) if min <= max => {
                if value.is_nan() {
                    min
                } else {
                    value.clamp(min, max)
                }
            }
            _ => value,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeSupplier(BTreeMap<String, AttributeInstance>);

#[derive(Clone, Debug, Default)]
pub struct AttributeSupplierBuilder(BTreeMap<String, AttributeInstance>);

impl AttributeSupplier {
    pub fn builder() -> AttributeSupplierBuilder {
        AttributeSupplierBuilder::default()
    }
    pub fn instance(&self, key: &str) -> Option<&AttributeInstance> {
        self.0.get(key)
    }
    pub fn base_value(&self, key: &str) -> Option<f64> {
        Some(self.instance(key)?.base_value)
    }
    pub fn value(&self, key: &str) -> Option<f64> {
        Some(self.instance(key)?.value())
    }
    pub fn modifier_value(&self, key: &str, modifier: &str) -> Option<f64> {
        Some(self.instance(key)?.modifiers.get(modifier)?.amount)
    }
    pub fn has_attribute(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    pub fn has_modifier(&self, key: &str, modifier: &str) -> bool {
        self.modifier_value(key, modifier).is_some()
    }
    pub fn create_instance(&self, key: &str) -> Option<AttributeInstance> {
        self.instance(key).cloned()
    }
}

impl AttributeSupplierBuilder {
    pub fn add_default(self, attribute: AttributeDefinition<'_>) -> Self {
        self.add_with_base_value(attribute, attribute.default_value)
    }
    pub fn add_with_base_value(self, attribute: AttributeDefinition<'_>, base_value: f64) -> Self {
        let mut instance = AttributeInstance::new(base_value);
        instance.bounds = attribute.bounds;
        self.add_instance(attribute.id, instance)
    }
    pub fn add(self, key: impl Into<String>, base_value: f64) -> Self {
        self.add_instance(key, AttributeInstance::new(base_value))
    }
    pub fn add_instance(mut self, key: impl Into<String>, instance: AttributeInstance) -> Self {
        self.0.insert(key.into(), instance);
        self
    }
    pub fn build(self) -> AttributeSupplier {
        AttributeSupplier(self.0)
    }
}
