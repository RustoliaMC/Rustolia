//! Bukkit's entity type catalog. Legacy IDs are distinct from network IDs.

use super::handle::invoke;
use super::superinterfaces::Attributable;
use super::{Capability, EntityBackend, ObjectRef, Operation, Result, SpawnCategory};

macro_rules! entity_catalog {
    ($($variant:ident => $name:literal, $key:expr, $class:expr, $id:expr, $spawnable:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum EntityType { $($variant),+ }

        impl EntityType {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Java enum constant name.
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            pub const fn key(self) -> Option<&'static str> {
                match self { $(Self::$variant => $key),+ }
            }

            /// Bukkit's legacy name, without the namespace.
            pub fn legacy_name(self) -> Option<&'static str> {
                self.key()?.strip_prefix("minecraft:")
            }

            pub const fn interface(self) -> Option<Capability> {
                match self { $(Self::$variant => $class),+ }
            }

            pub const fn legacy_id(self) -> i16 {
                match self { $(Self::$variant => $id),+ }
            }

            /// Whether Bukkit can spawn the type without additional information.
            pub const fn is_spawnable(self) -> bool {
                match self { $(Self::$variant => $spawnable),+ }
            }
        }
    };
}

include!("entity_catalog.rs");

impl EntityType {
    pub fn supports(self, capability: Capability) -> bool {
        self.interface().is_some_and(|kind| kind.is_a(capability))
    }

    pub fn is_alive(self) -> bool {
        self.supports(Capability::LivingEntity)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.key() == Some(key))
    }

    pub fn from_enum_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.name() == name)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| {
            kind.legacy_name()
                .is_some_and(|legacy| legacy.eq_ignore_ascii_case(name))
        })
    }

    /// Resolves a legacy Bukkit ID using Paper's signed-short conversion.
    pub fn from_id(id: i32) -> Option<Self> {
        if id > i32::from(i16::MAX) {
            return None;
        }
        let id = id as i16;
        if id <= 0 {
            return None;
        }
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.legacy_id() == id)
    }

    /// Delegates to the host registry, as Paper does.
    pub fn translation_key(self, backend: &mut dyn EntityBackend) -> Result<Option<String>> {
        if self == Self::Unknown {
            return Ok(None);
        }
        self.query(backend, "translationKey").map(Some)
    }

    /// Delegates to the host registry, as Paper does.
    pub fn spawn_category(self, backend: &mut dyn EntityBackend) -> Result<Option<SpawnCategory>> {
        if self == Self::Unknown {
            return Ok(None);
        }
        self.query(backend, "getSpawnCategory").map(Some)
    }

    pub fn has_default_attributes(self, backend: &mut dyn EntityBackend) -> Result<bool> {
        if self == Self::Unknown {
            return Ok(false);
        }
        self.query(backend, "hasDefaultAttributes")
    }

    pub fn default_attributes(
        self,
        backend: &mut dyn EntityBackend,
    ) -> Result<Option<ObjectRef<dyn Attributable>>> {
        if !self.has_default_attributes(backend)? {
            return Ok(None);
        }
        self.query(backend, "getDefaultAttributes").map(Some)
    }

    fn query<T: 'static>(self, backend: &mut dyn EntityBackend, name: &'static str) -> Result<T> {
        invoke(
            backend,
            None,
            Operation::new("org.bukkit.entity.EntityType", name, &[]),
            &[&self],
        )
    }
}
