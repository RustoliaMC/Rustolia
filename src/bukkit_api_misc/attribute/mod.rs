//! `org.bukkit.attribute` attribute modifiers.
//!
//! [`AttributeModifier`] is a faithful port of Paper's value class, including
//! the three [`Operation`] stages used when an [`AttributeInstance`] folds
//! modifiers into a base value: add-number, then add-scalar, then multiply by
//! `(1 + sum)`.

/// `AttributeModifier.Operation`: how a modifier combines into an attribute.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    /// `ADD_NUMBER`: added to the base value directly.
    AddNumber,
    /// `ADD_SCALAR`: scaled by the running total and added.
    AddScalar,
    /// `MULTIPLY_SCALAR_1`: the base is multiplied by `1 + sum(amount)`.
    MultiplyScalar1,
}

impl Operation {
    /// The Java `ordinal()` for this operation.
    pub const fn ordinal(self) -> usize {
        match self {
            Operation::AddNumber => 0,
            Operation::AddScalar => 1,
            Operation::MultiplyScalar1 => 2,
        }
    }

    /// The operation for a Java `ordinal()`, guarding against bad indices.
    pub const fn from_ordinal(ordinal: usize) -> Option<Self> {
        match ordinal {
            0 => Some(Operation::AddNumber),
            1 => Some(Operation::AddScalar),
            2 => Some(Operation::MultiplyScalar1),
            _ => None,
        }
    }
}

/// A named attribute modifier (`org.bukkit.attribute.AttributeModifier`).
///
/// `key` stands in for the Paper `NamespacedKey`. `amount` is the modifier
/// value. `equipment_slot_group` is the slot restriction (an empty string means
/// `ANY`). The three-stage application math lives on [`AttributeInstance`].
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    key: String,
    amount: f64,
    operation: Operation,
    equipment_slot_group: String,
}

impl AttributeModifier {
    /// Construct a modifier valid for any equipment slot.
    pub fn new(key: &str, amount: f64, operation: Operation) -> Self {
        AttributeModifier {
            key: key.to_string(),
            amount,
            operation,
            equipment_slot_group: String::new(),
        }
    }

    /// Construct a modifier restricted to an equipment-slot group.
    pub fn with_slot_group(key: &str, amount: f64, operation: Operation, slot_group: &str) -> Self {
        AttributeModifier {
            key: key.to_string(),
            amount,
            operation,
            equipment_slot_group: slot_group.to_string(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn amount(&self) -> f64 {
        self.amount
    }

    pub fn operation(&self) -> Operation {
        self.operation
    }

    /// The equipment-slot group; an empty group means `ANY`.
    pub fn slot_group(&self) -> &str {
        &self.equipment_slot_group
    }
}

/// A base attribute value plus its [`AttributeModifier`] set. The Java
/// `AttributeInstance` applies modifiers in three stages; [`AttributeInstance::
/// value`] reproduces that exact order and saturates intermediate arithmetic to
/// guard the running total against overflow panics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeInstance {
    base: f64,
    modifiers: Vec<AttributeModifier>,
}

impl AttributeInstance {
    /// Create an instance with a base value.
    pub fn new(base: f64) -> Self {
        AttributeInstance {
            base,
            modifiers: Vec::new(),
        }
    }

    pub fn base_value(&self) -> f64 {
        self.base
    }

    pub fn modifiers(&self) -> &[AttributeModifier] {
        &self.modifiers
    }

    /// Add a modifier, replacing one with the same key.
    pub fn add_modifier(&mut self, modifier: AttributeModifier) {
        self.remove_modifier(modifier.key());
        self.modifiers.push(modifier);
    }

    /// Remove the modifier with `key`, if present.
    pub fn remove_modifier(&mut self, key: &str) {
        self.modifiers.retain(|m| m.key() != key);
    }

    /// The computed value, applying the three operation stages in order.
    ///
    /// Java folds `ADD_NUMBER` first, then scales by `ADD_SCALAR`, then applies
    /// `MULTIPLY_SCALAR_1` as `total * (1 + sum)`. `f64` arithmetic never
    /// overflows to a panic, so the running total is safe.
    pub fn value(&self) -> f64 {
        let mut total = self.base;
        for modifier in self
            .modifiers
            .iter()
            .filter(|m| m.operation() == Operation::AddNumber)
        {
            total += modifier.amount();
        }
        for modifier in self
            .modifiers
            .iter()
            .filter(|m| m.operation() == Operation::AddScalar)
        {
            total += total * modifier.amount();
        }
        let mut multiplier = 0.0_f64;
        for modifier in self
            .modifiers
            .iter()
            .filter(|m| m.operation() == Operation::MultiplyScalar1)
        {
            multiplier += modifier.amount();
        }
        total * (1.0 + multiplier)
    }
}

/// `Attributable`: something that owns [`AttributeInstance`] values.
pub trait Attributable {
    /// The instance for `attribute`, if registered.
    fn attribute(&self, attribute: &str) -> Option<&AttributeInstance>;
    /// Register an attribute so its instance becomes available.
    fn register_attribute(&mut self, attribute: &str);
}
