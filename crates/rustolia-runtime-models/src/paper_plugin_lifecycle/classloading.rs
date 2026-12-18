//! Classloader group policy. The JVM adapter performs lookup, class definition,
//! package sealing, bytecode transformation and per-class synchronization.

use super::{
    dependency::DependencyContext,
    host::LoaderHandle,
    metadata::{PluginKind, PluginMeta, valid_namespace},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassLoaderGroup {
    Singleton,
    Global,
    Dependencies,
    Spigot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassLookup {
    pub loader: LoaderHandle,
    pub include_libraries: bool,
}

/// A VM lookup returns an empty result for a missing class and an error for
/// linkage, verification or I/O failures.
pub trait ClassLoaderHost {
    type Class;
    type Error;

    /// Parent delegation and the requester's archive. The adapter defines
    /// classes with the archive manifest, code source and signers.
    fn parent_or_archive(
        &mut self,
        loader: LoaderHandle,
        class: &str,
        resolve: bool,
    ) -> Result<Option<Self::Class>, Self::Error>;

    fn library(
        &mut self,
        loader: LoaderHandle,
        class: &str,
    ) -> Result<Option<Self::Class>, Self::Error>;

    /// Group candidates may use their own archive and, when allowed, their
    /// libraries. The adapter serializes group lookups by class name.
    fn candidate(
        &mut self,
        candidate: ClassLookup,
        class: &str,
        resolve: bool,
    ) -> Result<Option<Self::Class>, Self::Error>;
}

/// The pinned Paper class modifier returns bytes unchanged. The host can
/// supply its JVM-specific compatibility transformer at class definition.
pub trait ClassBytecodeModifier {
    fn modify(&self, meta: &PluginMeta, bytecode: Vec<u8>) -> Vec<u8>;
}

#[derive(Default)]
pub struct PaperBytecodeModifier;

impl ClassBytecodeModifier for PaperBytecodeModifier {
    fn modify(&self, _meta: &PluginMeta, bytecode: Vec<u8>) -> Vec<u8> {
        bytecode
    }
}

struct RegisteredLoader {
    handle: LoaderHandle,
    meta: PluginMeta,
    group: ClassLoaderGroup,
    context: DependencyContext,
}

#[derive(Default)]
pub struct Classloading {
    loaders: Vec<RegisteredLoader>,
}

impl Classloading {
    pub fn register(
        &mut self,
        handle: LoaderHandle,
        meta: &PluginMeta,
        group: ClassLoaderGroup,
        context: DependencyContext,
    ) {
        self.unregister(handle);
        self.loaders.push(RegisteredLoader {
            handle,
            meta: meta.clone(),
            group,
            context,
        });
    }

    pub fn configure(
        &mut self,
        handle: LoaderHandle,
        meta: &PluginMeta,
        context: &DependencyContext,
    ) {
        let group = match meta.kind() {
            PluginKind::Spigot => ClassLoaderGroup::Spigot,
            PluginKind::Paper if meta.open_classloader => ClassLoaderGroup::Global,
            PluginKind::Paper => ClassLoaderGroup::Dependencies,
        };
        // An open classloader is registered once. Spigot retains its global position.
        if let Some(entry) = self
            .loaders
            .iter_mut()
            .find(|entry| entry.handle == handle && entry.group == group)
            && group != ClassLoaderGroup::Dependencies
        {
            entry.context = context.clone();
        } else {
            self.register(handle, meta, group, context.clone());
        }
    }

    pub fn unregister(&mut self, handle: LoaderHandle) {
        self.loaders.retain(|entry| entry.handle != handle);
    }

    /// Resolve a class using Paper's local, library, then group precedence.
    pub fn load_class<H: ClassLoaderHost>(
        &self,
        host: &mut H,
        requester: LoaderHandle,
        class: &str,
        resolve: bool,
        prioritize_requester: bool,
    ) -> Result<Option<H::Class>, H::Error> {
        if let Some(found) = host.parent_or_archive(requester, class, resolve)? {
            return Ok(Some(found));
        }
        if let Some(found) = host.library(requester, class)? {
            return Ok(Some(found));
        }
        for candidate in self.candidates(requester, class, prioritize_requester) {
            let resolve = resolve && !(prioritize_requester && candidate.loader == requester);
            if let Some(found) = host.candidate(candidate, class, resolve)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Search the requester's own class path before using these group candidates.
    /// A group lookup disables recursive group lookup in each candidate.
    pub fn candidates(
        &self,
        requester: LoaderHandle,
        class: &str,
        prioritize_requester: bool,
    ) -> Vec<ClassLookup> {
        if !valid_namespace(class) {
            return Vec::new();
        }
        let Some(owner) = self.loaders.iter().find(|entry| entry.handle == requester) else {
            return Vec::new();
        };
        let lookup = |candidate: &RegisteredLoader| {
            let dependency = || {
                owner
                    .context
                    .is_transitive_dependency(&owner.meta, &candidate.meta)
            };
            match owner.group {
                _ if candidate.group == ClassLoaderGroup::Singleton
                    && candidate.handle != requester =>
                {
                    None
                }
                ClassLoaderGroup::Singleton if candidate.handle != requester => None,
                ClassLoaderGroup::Dependencies if !dependency() => None,
                _ => Some(ClassLookup {
                    loader: candidate.handle,
                    include_libraries: owner.group != ClassLoaderGroup::Spigot || dependency(),
                }),
            }
        };
        if prioritize_requester {
            lookup(owner)
                .into_iter()
                .chain(
                    self.loaders
                        .iter()
                        .filter(|entry| entry.handle != requester)
                        .filter_map(lookup),
                )
                .collect()
        } else {
            self.loaders.iter().filter_map(lookup).collect()
        }
    }
}
