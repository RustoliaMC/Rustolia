use std::any::{Any, type_name};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use super::{Capability, EntityType};

/// Host-issued identity. Hosts should change the generation when reusing a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityHandle {
    pub slot: u64,
    pub generation: u64,
}

impl EntityHandle {
    pub const fn new(slot: u64, generation: u64) -> Self {
        Self { slot, generation }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Entity(EntityType),
    Interface(Capability),
}

impl ObjectKind {
    pub fn supports(self, needed: Capability) -> bool {
        match self {
            Self::Entity(kind) => kind.supports(needed),
            Self::Interface(actual) => actual.is_a(needed),
        }
    }
}

/// Java member identity. Parameter types preserve overload identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Operation {
    pub owner: &'static str,
    pub name: &'static str,
    pub parameters: &'static [&'static str],
}

impl Operation {
    pub const fn new(
        owner: &'static str,
        name: &'static str,
        parameters: &'static [&'static str],
    ) -> Self {
        Self {
            owner,
            name,
            parameters,
        }
    }

    /// Whether Canvas leaves the operation unmarked by its region-threading
    /// Unsupported annotation.
    pub fn is_canvas_supported(self) -> bool {
        self.owner != "org.bukkit.entity.Entity" || self.name != "teleport"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    Missing(EntityHandle),
    UnsupportedCapability {
        handle: EntityHandle,
        capability: Capability,
    },
    UnsupportedOperation(Operation),
    InvalidReply {
        operation: Operation,
        expected: &'static str,
    },
    Host(String),
}

impl fmt::Display for EntityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(handle) => write!(f, "entity or API object {handle:?} is unavailable"),
            Self::UnsupportedCapability { handle, capability } => {
                write!(
                    f,
                    "{handle:?} does not implement {}",
                    capability.java_name()
                )
            }
            Self::UnsupportedOperation(op) => write!(f, "{}.{} is unavailable", op.owner, op.name),
            Self::InvalidReply {
                operation,
                expected,
            } => {
                write!(
                    f,
                    "{}.{} must return {expected}",
                    operation.owner, operation.name
                )
            }
            Self::Host(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EntityError {}

pub type Result<T> = std::result::Result<T, EntityError>;

/// Server entry point for operations on entity and service handles.
///
/// Arguments and replies use the concrete Rust types in the method signatures.
/// A server can use `downcast_ref` on an argument or return an error for an unsupported
/// operation. A static operation has no receiver.
pub trait EntityBackend {
    fn kind(&self, handle: EntityHandle) -> Result<ObjectKind>;

    fn invoke(
        &mut self,
        receiver: Option<EntityHandle>,
        operation: Operation,
        arguments: &[&dyn Any],
    ) -> Result<Box<dyn Any>>;
}

pub(crate) fn invoke<R: 'static>(
    backend: &mut dyn EntityBackend,
    receiver: Option<EntityHandle>,
    operation: Operation,
    arguments: &[&dyn Any],
) -> Result<R> {
    decode(backend.invoke(receiver, operation, arguments)?, operation)
}

fn decode<R: 'static>(reply: Box<dyn Any>, operation: Operation) -> Result<R> {
    reply
        .downcast::<R>()
        .map(|reply| *reply)
        .map_err(|_| EntityError::InvalidReply {
            operation,
            expected: type_name::<R>(),
        })
}

/// Associates a trait object with its Java interface.
pub trait Interface {
    const CAPABILITY: Capability;
    const OPERATIONS: &'static [Operation];
}

/// Compile-time proof that one Bukkit interface includes another.
pub trait IsA<T: ?Sized> {}

/// Typed identity of an entity or another API object.
pub struct ObjectRef<C: ?Sized> {
    handle: EntityHandle,
    interface: PhantomData<fn() -> C>,
}

impl<C: ?Sized> Copy for ObjectRef<C> {}
impl<C: ?Sized> Clone for ObjectRef<C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<C: ?Sized> fmt::Debug for ObjectRef<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.handle.fmt(f)
    }
}
impl<C: ?Sized> PartialEq for ObjectRef<C> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}
impl<C: ?Sized> Eq for ObjectRef<C> {}
impl<C: ?Sized> Hash for ObjectRef<C> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.handle.hash(state);
    }
}

impl<C: Interface + ?Sized> ObjectRef<C> {
    pub fn checked(backend: &dyn EntityBackend, handle: EntityHandle) -> Result<Self> {
        require(backend, handle, C::CAPABILITY)?;
        Ok(Self {
            handle,
            interface: PhantomData,
        })
    }

    pub const fn handle(self) -> EntityHandle {
        self.handle
    }

    pub fn upcast<T: Interface + ?Sized>(self) -> ObjectRef<T>
    where
        C: IsA<T>,
    {
        ObjectRef {
            handle: self.handle,
            interface: PhantomData,
        }
    }

    pub fn cast<T: Interface + ?Sized>(self, backend: &dyn EntityBackend) -> Result<ObjectRef<T>> {
        ObjectRef::checked(backend, self.handle)
    }

    pub fn bind(self, backend: &mut dyn EntityBackend) -> Result<Bound<'_, C>> {
        require(backend, self.handle, C::CAPABILITY)?;
        Ok(Bound {
            backend,
            reference: self,
        })
    }
}

fn require(
    backend: &dyn EntityBackend,
    handle: EntityHandle,
    capability: Capability,
) -> Result<()> {
    if backend.kind(handle)?.supports(capability) {
        Ok(())
    } else {
        Err(EntityError::UnsupportedCapability { handle, capability })
    }
}

/// A checked view on a host object. Each call resolves its handle again.
pub struct Bound<'a, C: ?Sized> {
    backend: &'a mut dyn EntityBackend,
    reference: ObjectRef<C>,
}

impl<C: Interface + ?Sized> Bound<'_, C> {
    pub const fn reference(&self) -> ObjectRef<C> {
        self.reference
    }
}

pub(crate) mod sealed {
    use super::*;

    pub trait Receiver {
        fn dispatch(&mut self, operation: Operation, args: &[&dyn Any]) -> Result<Box<dyn Any>>;
    }

    impl<C: Interface + ?Sized> Receiver for Bound<'_, C> {
        fn dispatch(&mut self, operation: Operation, args: &[&dyn Any]) -> Result<Box<dyn Any>> {
            let handle = self.reference.handle;
            require(self.backend, handle, C::CAPABILITY)?;
            let owner = Capability::from_java_name(operation.owner)
                .filter(|owner| C::CAPABILITY.is_a(*owner))
                .ok_or(EntityError::UnsupportedOperation(operation))?;
            if !owner.declared_operations().contains(&operation) {
                return Err(EntityError::UnsupportedOperation(operation));
            }
            self.backend.invoke(Some(handle), operation, args)
        }
    }

    pub(crate) fn call<R: 'static>(
        receiver: &mut (impl Receiver + ?Sized),
        operation: Operation,
        args: &[&dyn Any],
    ) -> Result<R> {
        decode(receiver.dispatch(operation, args)?, operation)
    }
}
