use std::{
    fmt,
    marker::PhantomData,
    thread::{self, ThreadId},
};

use super::{EntityClass, Method, NamespacedKey, Value};

/// A host-issued identifier. Its identity must never be reused after despawn.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityHandle(pub u64);

/// An owning region and its assignment generation. A move away and back must advance the generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegionToken {
    pub region: u64,
    pub generation: u64,
    pub thread: ThreadId,
}

impl RegionToken {
    pub fn current(region: u64, generation: u64) -> Self {
        Self {
            region,
            generation,
            thread: thread::current().id(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityIdentity {
    /// External entity classes can participate as arguments without registering a projection.
    pub class: Option<EntityClass>,
    pub owner: RegionToken,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidHandle(EntityHandle),
    WrongClass {
        expected: EntityClass,
        actual: Option<EntityClass>,
    },
    WrongThread(EntityHandle),
    WrongRegion(EntityHandle),
    StaleOwner(EntityHandle),
    UnknownMethod,
    InvalidArgument(&'static str),
    InvalidResult(&'static str),
    InvalidKey,
    UnregisteredKey(NamespacedKey),
    UnknownWorld,
    InvalidState(&'static str),
    Unsupported(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

/// A resolved, owning-region transaction. Native field reads and calls use the same
/// state and ownership snapshot as identity resolution.
pub trait EntityAccess {
    fn identity(&self, handle: EntityHandle) -> Option<EntityIdentity>;

    /// Check the region currently executing this transaction. Workers can be reused
    /// across regions, so the owning thread ID alone is insufficient.
    fn owns_region(&self, owner: RegionToken) -> bool;
    fn read(&mut self, entity: EntityHandle, field: &'static str) -> Result<Value, Error>;
    fn write(
        &mut self,
        entity: EntityHandle,
        field: &'static str,
        value: Value,
    ) -> Result<(), Error>;
    fn call(
        &mut self,
        entity: EntityHandle,
        operation: NativeCall,
        args: &[Value],
    ) -> Result<Value, Error>;
    fn registry_contains(&self, registry: &'static str, key: &NamespacedKey) -> bool;
}

/// Adapter for the Rust runtime. Keep this transaction synchronous and hold ownership
/// stable across the closure, including any read/modify/write sequences. An operation
/// that schedules work must revalidate its owner when the scheduled work executes.
pub trait EntityHost {
    fn transaction<R>(
        &mut self,
        run: impl FnOnce(&mut dyn EntityAccess) -> Result<R, Error>,
    ) -> Result<R, Error>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeCall {
    /// A native entity member, including engine-side setters with side effects.
    Member(&'static str),
    /// A world, connection, item, or other compound operation surfaced by the host.
    Adapter(&'static Method),
}

fn resolve(access: &dyn EntityAccess, handle: EntityHandle) -> Result<EntityIdentity, Error> {
    if handle.0 == 0 {
        return Err(Error::InvalidHandle(handle));
    }
    access.identity(handle).ok_or(Error::InvalidHandle(handle))
}

pub(crate) fn check_related(access: &dyn EntityAccess, handle: EntityHandle) -> Result<(), Error> {
    check_owner(access, handle, resolve(access, handle)?.owner)
}

fn check_owner(
    access: &dyn EntityAccess,
    handle: EntityHandle,
    owner: RegionToken,
) -> Result<(), Error> {
    if owner.thread != thread::current().id() {
        return Err(Error::WrongThread(handle));
    }
    if !access.owns_region(owner) {
        return Err(Error::WrongRegion(handle));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityView {
    handle: EntityHandle,
    class: EntityClass,
    owner: RegionToken,
}

impl EntityView {
    pub fn bind(
        host: &mut impl EntityHost,
        handle: EntityHandle,
        class: EntityClass,
    ) -> Result<Self, Error> {
        host.transaction(|access| {
            let identity = resolve(access, handle)?;
            check_owner(access, handle, identity.owner)?;
            if !identity.class.is_some_and(|actual| actual.is_a(class)) {
                return Err(Error::WrongClass {
                    expected: class,
                    actual: identity.class,
                });
            }
            Ok(Self {
                handle,
                class,
                owner: identity.owner,
            })
        })
    }

    pub const fn handle(self) -> EntityHandle {
        self.handle
    }
    pub const fn class(self) -> EntityClass {
        self.class
    }
    pub const fn owner(self) -> RegionToken {
        self.owner
    }

    pub(crate) fn access<R>(
        self,
        host: &mut impl EntityHost,
        run: impl FnOnce(&mut dyn EntityAccess, EntityHandle) -> Result<R, Error>,
    ) -> Result<R, Error> {
        if self.owner.thread != thread::current().id() {
            return Err(Error::WrongThread(self.handle));
        }
        host.transaction(|access| {
            let identity = resolve(access, self.handle)?;
            if identity.owner != self.owner {
                return Err(Error::StaleOwner(self.handle));
            }
            check_owner(access, self.handle, self.owner)?;
            if !identity.class.is_some_and(|actual| actual.is_a(self.class)) {
                return Err(Error::WrongClass {
                    expected: self.class,
                    actual: identity.class,
                });
            }
            run(access, self.handle)
        })
    }

    /// Resolve an overload by its Bukkit method name and declared Java parameter types.
    pub fn invoke(
        self,
        host: &mut impl EntityHost,
        name: &str,
        signature: &[&str],
        args: &[Value],
    ) -> Result<Value, Error> {
        self.class
            .method(name, signature)
            .ok_or(Error::UnknownMethod)?
            .invoke(self, host, args)
    }
}

pub trait ViewClass {
    const CLASS: EntityClass;
}

#[derive(Debug, Eq, PartialEq)]
pub struct TypedView<C> {
    view: EntityView,
    marker: PhantomData<fn() -> C>,
}

impl<C> Copy for TypedView<C> {}
impl<C> Clone for TypedView<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C: ViewClass> TypedView<C> {
    pub fn bind(host: &mut impl EntityHost, handle: EntityHandle) -> Result<Self, Error> {
        Ok(Self {
            view: EntityView::bind(host, handle, C::CLASS)?,
            marker: PhantomData,
        })
    }

    pub const fn view(self) -> EntityView {
        self.view
    }
    pub const fn handle(self) -> EntityHandle {
        self.view.handle()
    }
}
