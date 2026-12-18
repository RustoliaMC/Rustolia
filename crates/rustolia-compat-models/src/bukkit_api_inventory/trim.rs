//! Registry-scoped armor trims.
use super::Key;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Debug)]
struct TrimEntry {
    key: Key,
    description: String,
    translation_key: String,
}

macro_rules! trim_entry {
    ($name:ident, $prefix:literal, [$($path:literal),+ $(,)?]) => {
        #[derive(Clone, Debug)]
        pub struct $name(Arc<TrimEntry>);
        impl $name {
            pub const VANILLA_KEYS: &'static [&'static str] = &[$(concat!("minecraft:", $path)),+];

            /// Creates an inlined registry entry. Clones share the same registry identity.
            pub fn create(key: Key, description: impl Into<String>, translation_key: impl Into<String>) -> Self {
                Self(Arc::new(TrimEntry { key, description: description.into(), translation_key: translation_key.into() }))
            }
            pub fn key(&self) -> &Key { &self.0.key }
            pub fn description(&self) -> &str { &self.0.description }
            pub fn translation_key(&self) -> &str { &self.0.translation_key }

            pub fn vanilla(key: &str) -> Option<Self> {
                use std::sync::LazyLock;
                static ENTRIES: LazyLock<Vec<$name>> = LazyLock::new(|| {
                    $name::VANILLA_KEYS.iter().filter_map(|key| {
                        let translation_key = format!("{}.{}", $prefix, key.replace(':', "."));
                        Some($name::create(Key::new(key).ok()?, translation_key.clone(), translation_key))
                    }).collect()
                });
                ENTRIES.iter().find(|entry| entry.key().as_str() == key).cloned()
            }

            pub fn vanilla_entries() -> impl Iterator<Item = Self> {
                Self::VANILLA_KEYS.iter().filter_map(|key| Self::vanilla(key))
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
        }
        impl Eq for $name {}
        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) { Arc::as_ptr(&self.0).hash(state); }
        }
    };
}

trim_entry!(
    TrimMaterial,
    "trim_material",
    [
        "amethyst",
        "copper",
        "diamond",
        "emerald",
        "gold",
        "iron",
        "lapis",
        "netherite",
        "quartz",
        "redstone",
        "resin"
    ]
);
trim_entry!(
    TrimPattern,
    "trim_pattern",
    [
        "bolt",
        "coast",
        "dune",
        "eye",
        "flow",
        "host",
        "raiser",
        "rib",
        "sentry",
        "shaper",
        "silence",
        "snout",
        "spire",
        "tide",
        "vex",
        "ward",
        "wayfinder",
        "wild"
    ]
);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ArmorTrim {
    pub material: TrimMaterial,
    pub pattern: TrimPattern,
}
