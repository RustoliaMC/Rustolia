//! Paper registry entry data and builders.

// Entry structs are immutable after construction. Builders distinguish required
// fields from fields that have the same defaults as Paper's empty builders.
macro_rules! entry {
    ($entry:ident, $builder:ident {
        required { $($field:ident : $ty:ty => $set:ident $(, $check:expr)?;)* }
        defaults { $($optional:ident : $opt_ty:ty = $default:expr => $set_opt:ident $(, $check_opt:expr)?;)* }
    }) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $entry { $($field: $ty,)* $($optional: $opt_ty,)* }

        impl $entry {
            pub fn builder() -> $builder { $builder::default() }
            $(pub fn $field(&self) -> &$ty { &self.$field })*
            $(pub fn $optional(&self) -> &$opt_ty { &self.$optional })*
        }

        #[derive(Clone, Debug)]
        pub struct $builder { $($field: Option<$ty>,)* $($optional: $opt_ty,)* }

        impl Default for $builder {
            fn default() -> Self {
                Self { $($field: None,)* $($optional: $default,)* }
            }
        }

        impl $builder {
            $(pub fn $field(&self) -> Result<&$ty> {
                super::required(self.$field.as_ref(), stringify!($field))
            })*
            $(pub fn $optional(&self) -> &$opt_ty { &self.$optional })*
            $(entry!(@setter $field, $set, $ty, Some $(, $check)?);)*
            $(entry!(@setter $optional, $set_opt, $opt_ty, identity $(, $check_opt)?);)*
            pub fn build(self) -> Result<$entry> { <Self as RegistryBuilder<$entry>>::build(self) }
        }

        impl RegistryBuilder<$entry> for $builder {
            fn from_entry(entry: &$entry) -> Self {
                Self { $($field: Some(entry.$field.clone()),)* $($optional: entry.$optional.clone(),)* }
            }

            fn build(self) -> Result<$entry> {
                Ok($entry { $($field: super::required(self.$field, stringify!($field))?,)* $($optional: self.$optional,)* })
            }
        }
    };
    (@wrap Some, $value:ident) => { Some($value) };
    (@wrap identity, $value:ident) => { $value };
    (@setter $field:ident, $set:ident, $ty:ty, $wrap:ident, $check:expr) => {
        pub fn $set(&mut self, value: $ty) -> Result<&mut Self> {
            ($check)(&value, stringify!($field))?;
            self.$field = entry!(@wrap $wrap, value);
            Ok(self)
        }
    };
    (@setter $field:ident, $set:ident, $ty:ty, $wrap:ident) => {
        pub fn $set(&mut self, value: $ty) -> &mut Self {
            self.$field = entry!(@wrap $wrap, value);
            self
        }
    };
}

pub mod client;
pub mod dialog;
mod entries;
mod sulfur_cube;

pub use client::ClientTextureAsset;
pub use dialog::{DialogBuilder, DialogRegistryEntry};
pub use entries::*;
pub use sulfur_cube::*;

use super::{Registry, RegistryError, RegistryKey, Result, TypedKey, check_registry, registries};

/// A value being configured before insertion or inlining.
pub trait RegistryBuilder<T>: Default {
    fn from_entry(entry: &T) -> Self;
    fn build(self) -> Result<T>;
}

/// Selects exactly one empty or pre-filled builder for a registration.
pub struct RegistryBuilderFactory<'a, T, B> {
    key: RegistryKey<T>,
    registry: Option<&'a Registry<T>>,
    selected: Option<B>,
}

impl<'a, T, B: RegistryBuilder<T>> RegistryBuilderFactory<'a, T, B> {
    pub fn new(key: RegistryKey<T>) -> Self {
        Self {
            key,
            registry: None,
            selected: None,
        }
    }

    pub fn with_registry(registry: &'a Registry<T>) -> Self {
        Self {
            registry: Some(registry),
            ..Self::new(registry.registry_key().clone())
        }
    }

    pub fn empty(&mut self) -> Result<&mut B> {
        if self.selected.is_some() {
            return Err(RegistryError::BuilderAlreadyCreated);
        }
        Ok(self.selected.insert(B::default()))
    }

    pub fn copy_from(&mut self, key: &TypedKey<T>) -> Result<&mut B> {
        if self.selected.is_some() {
            return Err(RegistryError::BuilderAlreadyCreated);
        }
        check_registry(self.key.key(), key.registry_key().key())?;
        let source = self
            .registry
            .ok_or_else(|| RegistryError::MissingEntry(key.key().clone()))?
            .copy_source(key)?;
        Ok(self.selected.insert(B::from_entry(source)))
    }

    pub(crate) fn into_builder(self) -> Result<B> {
        self.selected.ok_or(RegistryError::BuilderNotCreated)
    }

    pub fn build(self) -> Result<T> {
        self.into_builder()?.build()
    }
}

/// A forward reference by key or an anonymous value available immediately.
#[derive(Clone, Debug, PartialEq)]
pub enum RegistryHolder<T, E = T> {
    Reference(TypedKey<T>),
    Inlined(E),
}

impl<T, E> From<TypedKey<T>> for RegistryHolder<T, E> {
    fn from(key: TypedKey<T>) -> Self {
        Self::Reference(key)
    }
}

impl<T> RegistryHolder<T> {
    pub fn resolve<'a>(&'a self, registry: &'a Registry<T>) -> Result<&'a T> {
        match self {
            Self::Reference(key) => registry
                .get_typed(key)?
                .ok_or_else(|| RegistryError::MissingEntry(key.key().clone())),
            Self::Inlined(value) => Ok(value),
        }
    }
}

/// The four anonymous-entry constructors exposed by Paper's inline provider.
/// Supplying registry storage enables copying entries already loaded or staged.
#[derive(Default)]
pub struct InlinedRegistryBuilderProvider<'a> {
    pub instruments: Option<&'a Registry<InstrumentRegistryEntry>>,
    pub dialogs: Option<&'a Registry<DialogRegistryEntry>>,
    pub trim_materials: Option<&'a Registry<TrimMaterialRegistryEntry>>,
    pub trim_patterns: Option<&'a Registry<TrimPatternRegistryEntry>>,
}

fn inline<T, B: RegistryBuilder<T>>(
    key: RegistryKey<T>,
    registry: Option<&Registry<T>>,
    configure: impl FnOnce(&mut RegistryBuilderFactory<'_, T, B>) -> Result<()>,
) -> Result<T> {
    let mut factory = if let Some(registry) = registry {
        check_registry(key.key(), registry.registry_key().key())?;
        RegistryBuilderFactory::with_registry(registry)
    } else {
        RegistryBuilderFactory::new(key)
    };
    configure(&mut factory)?;
    factory.build()
}

macro_rules! inline_entry {
    ($method:ident, $registry:ident, $field:ident, $entry:ty, $builder:ty) => {
        pub fn $method(
            &self,
            configure: impl FnOnce(&mut RegistryBuilderFactory<'_, $entry, $builder>) -> Result<()>,
        ) -> Result<$entry> {
            inline(registries::$registry, self.$field, configure)
        }
    };
}

impl InlinedRegistryBuilderProvider<'_> {
    inline_entry!(
        create_instrument,
        INSTRUMENT,
        instruments,
        InstrumentRegistryEntry,
        InstrumentBuilder
    );
    inline_entry!(
        create_dialog,
        DIALOG,
        dialogs,
        DialogRegistryEntry,
        DialogBuilder
    );
    inline_entry!(
        create_trim_material,
        TRIM_MATERIAL,
        trim_materials,
        TrimMaterialRegistryEntry,
        TrimMaterialBuilder
    );
    inline_entry!(
        create_trim_pattern,
        TRIM_PATTERN,
        trim_patterns,
        TrimPatternRegistryEntry,
        TrimPatternBuilder
    );
}

fn required<T>(value: Option<T>, field: &'static str) -> Result<T> {
    value.ok_or(RegistryError::MissingField(field))
}

fn validate(valid: bool, field: &'static str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(RegistryError::InvalidField(field))
    }
}

pub(super) fn range(value: i32, min: i32, max: i32, field: &'static str) -> Result<()> {
    validate((min..=max).contains(&value), field)
}

pub(super) fn positive(value: f32, field: &'static str) -> Result<()> {
    validate(value > 0.0 && value.is_finite(), field)
}

pub(super) fn nonnegative(value: f32, field: &'static str) -> Result<()> {
    validate(!value.is_sign_negative() && value.is_finite(), field)
}

/// Host-supplied rich text. The contents may be an encoded Adventure component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Component {
    Text(String),
    Translatable(String),
    Encoded(String),
}

impl Component {
    pub fn translatable(key: impl Into<String>) -> Self {
        Self::Translatable(key.into())
    }
}

impl From<&str> for Component {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}
