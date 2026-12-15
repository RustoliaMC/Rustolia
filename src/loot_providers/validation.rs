//! Registry and context validation for all branches of a provider graph.

use std::{collections::HashSet, io};

use super::{codec::invalid, context::ProviderRegistry, number::ProviderCondition};

pub struct Validation<'a> {
    pub registry: &'a ProviderRegistry,
    /// When absent, validate the graph without restricting loot parameters.
    pub allowed_parameters: Option<&'a [&'a str]>,
    pub validate_condition: fn(&ProviderCondition, Option<&[&str]>) -> io::Result<()>,
    active: HashSet<(&'static str, String)>,
}

impl<'a> Validation<'a> {
    pub fn new(registry: &'a ProviderRegistry) -> Self {
        Self {
            registry,
            allowed_parameters: None,
            validate_condition: |_, _| Ok(()),
            active: HashSet::new(),
        }
    }

    pub fn require(&self, parameter: Option<&str>) -> io::Result<()> {
        if let Some(parameter) = parameter {
            if self
                .allowed_parameters
                .is_some_and(|allowed| !allowed.contains(&parameter))
            {
                return Err(invalid(format!(
                    "missing loot context parameter {parameter}"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn reference(
        &mut self,
        registry: &'static str,
        key: &str,
        visit: impl FnOnce(&mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        let identity = (registry, key.to_owned());
        if !self.active.insert(identity.clone()) {
            return Err(invalid(format!("recursive {registry} reference {key}")));
        }
        let result = visit(self);
        self.active.remove(&identity);
        result
    }
}
