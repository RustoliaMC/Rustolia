//! `org.bukkit.permissions` permission model and [`PermissibleBase`] engine.
//!
//! [`PermissionDefault`], [`Permission`], [`PermissionAttachment`] and
//! [`PermissionAttachmentInfo`] are value types; [`PermissibleBase`] reproduces
//! Paper's effective-permission calculation, including child-permission
//! inheritance with the invert rule and a guard against cyclic children.

mod base;
mod default;
mod permission;

pub use base::{PermissibleBase, PermissionAttachmentInfo, PermissionRegistry};
pub use default::PermissionDefault;
pub use permission::{Permission, PermissionAttachment};

/// `PermissionRemovedExecutor`: callback fired when an attachment is removed.
pub trait PermissionRemovedExecutor {
    /// Invoked with the removed attachment.
    fn attachment_removed(&self, attachment: &PermissionAttachment);
}
