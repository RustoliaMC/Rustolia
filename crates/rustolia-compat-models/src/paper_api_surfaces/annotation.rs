//! Paper source annotations. Rust uses deprecation attributes for lifecycle
//! notices and generated source documentation for generated declarations.

/// Marks a member reserved for internal use.
pub struct DoNotUse;
/// Marks an API whose declarations are generated from the server registry.
pub struct GeneratedClass;
/// Marks API behavior that depends on the Minecraft version.
pub struct MinecraftVersionDependent;
