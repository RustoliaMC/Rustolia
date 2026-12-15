//! Registry-aware fixed references, inline values, and holder sets.
use serde_json::Value;

use super::{Holder, HolderLookup, LookupProvider, NamedHolderSet, RegistryResult};
use crate::core_math::core::normalize_identifier;

pub trait ElementCodec<T> {
    fn encode(&self, value: &T, context: Option<&LookupProvider<T>>) -> RegistryResult<Value>;
    fn decode(&self, value: &Value, context: Option<&LookupProvider<T>>) -> RegistryResult<T>;
}

pub trait HolderCodec<T> {
    fn encode(
        &self,
        holder: &Holder<T>,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Value>;
    fn decode(
        &self,
        value: &Value,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Holder<T>>;
}

pub struct RegistryFixedCodec {
    pub registry: String,
}

fn decode_key(value: &Value) -> Option<String> {
    normalize_identifier(value.as_str()?)
}

fn decode_reference<T>(lookup: &dyn HolderLookup<T>, key: &str) -> RegistryResult<Holder<T>> {
    lookup
        .get(key)
        .ok_or_else(|| format!("failed to get element {key} from registry {}", lookup.key()))
}

fn encode_reference<T>(
    holder: &Holder<T>,
    lookup: &dyn HolderLookup<T>,
) -> RegistryResult<Option<Value>> {
    if !holder.can_serialize_in(lookup) {
        return Err("element is not valid in current registry set".into());
    }
    Ok(holder.key().map(|key| Value::String(key.into())))
}

impl<T: 'static> HolderCodec<T> for RegistryFixedCodec {
    fn encode(
        &self,
        holder: &Holder<T>,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Value> {
        let lookup = context
            .and_then(|provider| provider.lookup(&self.registry))
            .ok_or_else(|| format!("can't access registry {}", self.registry))?;
        encode_reference(holder, lookup)?
            .ok_or_else(|| format!("elements from {} require a reference", self.registry))
    }

    fn decode(
        &self,
        value: &Value,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Holder<T>> {
        let lookup = context
            .and_then(|provider| provider.lookup(&self.registry))
            .ok_or_else(|| format!("can't access registry {}", self.registry))?;
        let key = decode_key(value).ok_or("expected an element identifier")?;
        decode_reference(lookup, &key)
    }
}

pub struct RegistryFileCodec<C> {
    pub registry: String,
    pub element_codec: C,
    pub allow_inline: bool,
}

impl<T: 'static, C: ElementCodec<T>> HolderCodec<T> for RegistryFileCodec<C> {
    fn encode(
        &self,
        holder: &Holder<T>,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Value> {
        if let Some(lookup) = context.and_then(|provider| provider.lookup(&self.registry))
            && let Some(reference) = encode_reference(holder, lookup)?
        {
            return Ok(reference);
        }
        self.element_codec.encode(holder.value()?, context)
    }

    fn decode(
        &self,
        value: &Value,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Holder<T>> {
        if let Some(provider) = context {
            if let Some(key) = decode_key(value) {
                return decode_reference(provider.lookup_or_throw(&self.registry)?, &key);
            }
            if !self.allow_inline {
                return Err("inline definitions not allowed here".into());
            }
        }
        self.element_codec
            .decode(value, context)
            .map(Holder::direct)
    }
}

pub enum HolderSet<T> {
    Direct(Vec<Holder<T>>),
    Named(NamedHolderSet<T>),
}

pub struct HolderSetCodec<C> {
    registry: String,
    element: C,
    always_use_list: bool,
}

impl<C> HolderSetCodec<C> {
    pub fn encode<T: 'static>(
        &self,
        set: &HolderSet<T>,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<Value>
    where
        C: HolderCodec<T>,
    {
        let entries = match set {
            HolderSet::Direct(entries) => entries,
            HolderSet::Named(named) => {
                if let Some(provider) = context {
                    let lookup = provider.lookup_or_throw(&self.registry)?;
                    if !named.can_serialize_in(lookup) {
                        return Err("holder set is not valid in current registry set".into());
                    }
                    return Ok(Value::String(format!("#{}", named.key)));
                }
                &named.entries
            }
        };
        if !self.always_use_list && entries.len() == 1 {
            return self.element.encode(&entries[0], context);
        }
        entries
            .iter()
            .map(|holder| self.element.encode(holder, context))
            .collect::<RegistryResult<Vec<_>>>()
            .map(Value::Array)
    }

    pub fn decode<T: 'static>(
        &self,
        value: &Value,
        context: Option<&LookupProvider<T>>,
    ) -> RegistryResult<HolderSet<T>>
    where
        C: HolderCodec<T>,
    {
        if let Some(key) = value
            .as_str()
            .and_then(|text| text.strip_prefix('#'))
            .and_then(normalize_identifier)
        {
            let provider = context.ok_or("registries are not available in this context")?;
            return provider
                .lookup_or_throw(&self.registry)?
                .get_tag_or_throw(&key)
                .map(HolderSet::Named);
        }
        let entries = if let Some(values) = value.as_array() {
            values
                .iter()
                .map(|entry| self.element.decode(entry, context))
                .collect::<RegistryResult<Vec<_>>>()?
        } else if !self.always_use_list {
            vec![self.element.decode(value, context)?]
        } else {
            return Err("expected a list of registry holders".into());
        };
        Ok(HolderSet::Direct(entries))
    }
}

pub struct RegistryCodecs;
impl RegistryCodecs {
    pub fn holder(registry: impl Into<String>) -> RegistryFixedCodec {
        RegistryFixedCodec {
            registry: registry.into(),
        }
    }
    pub fn inline_holder<C>(
        registry: impl Into<String>,
        element_codec: C,
        allow_inline: bool,
    ) -> RegistryFileCodec<C> {
        RegistryFileCodec {
            registry: registry.into(),
            element_codec,
            allow_inline,
        }
    }
    pub fn holder_set(
        registry: impl Into<String>,
        always_use_list: bool,
    ) -> HolderSetCodec<RegistryFixedCodec> {
        let registry = registry.into();
        HolderSetCodec {
            element: Self::holder(registry.clone()),
            registry,
            always_use_list,
        }
    }
    pub fn inline_holder_set<C>(
        registry: impl Into<String>,
        element_codec: C,
        always_use_list: bool,
    ) -> HolderSetCodec<RegistryFileCodec<C>> {
        let registry = registry.into();
        HolderSetCodec {
            element: Self::inline_holder(registry.clone(), element_codec, true),
            registry,
            always_use_list,
        }
    }
}
