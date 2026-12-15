//! Canvas 26.3 world file migrations.
//!
//! File fixes control layout and move data between files. Versioned NBT schema
//! conversion is supplied by the caller through [access::DataFixer].

pub mod access;
pub mod errors;
pub mod fixes;
pub mod operations;
mod runner;
pub mod vfs;

pub use errors::FileFixException;
pub use operations::FileFixUtil;
pub use runner::{
    Builder, FILE_FIXER_INTRODUCTION_VERSION, FileFix, FileFixerUpper, ProgressStatus,
    ProgressType, UpgradeEvent, UpgradeInProgress, UpgradeProgress,
};
pub use vfs::FileSystemCapabilities;

#[cfg(test)]
mod tests;
