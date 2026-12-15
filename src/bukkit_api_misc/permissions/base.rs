//! `org.bukkit.permissions.PermissibleBase` and `PermissionAttachmentInfo`.

use std::collections::{HashMap, HashSet};

use super::permission::{Permission, PermissionAttachment};

/// The effective record for one permission (`PermissionAttachmentInfo`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionAttachmentInfo {
    permission: String,
    /// The plugin owning the attachment that granted this, if any.
    attachment_owner: Option<String>,
    value: bool,
}

impl PermissionAttachmentInfo {
    /// Construct an effective-permission record.
    pub fn new(permission: &str, attachment_owner: Option<String>, value: bool) -> Self {
        PermissionAttachmentInfo {
            permission: permission.to_string(),
            attachment_owner,
            value,
        }
    }

    pub fn permission(&self) -> &str {
        &self.permission
    }

    pub fn attachment_owner(&self) -> Option<&str> {
        self.attachment_owner.as_deref()
    }

    pub fn value(&self) -> bool {
        self.value
    }
}

/// The permission registry, standing in for `PluginManager`'s permission
/// lookups that `PermissibleBase` relies on.
pub trait PermissionRegistry {
    /// `getPermission`: the registered permission with `name`.
    fn get_permission(&self, name: &str) -> Option<&Permission>;
    /// `getDefaultPermissions`: permissions whose default grants to `op`.
    fn default_permissions(&self, op: bool) -> Vec<&Permission>;
}

/// The effective-permission engine (`PermissibleBase`).
///
/// Effective permissions are computed lazily via [`PermissibleBase::
/// recalculate_permissions`] and cached until the next recalculation.
#[derive(Clone, Debug, Default)]
pub struct PermissibleBase {
    op: bool,
    attachments: Vec<PermissionAttachment>,
    permissions: HashMap<String, PermissionAttachmentInfo>,
}

impl PermissibleBase {
    /// A base for an operator or non-operator principal.
    pub fn new(op: bool) -> Self {
        PermissibleBase {
            op,
            attachments: Vec::new(),
            permissions: HashMap::new(),
        }
    }

    pub fn is_op(&self) -> bool {
        self.op
    }

    pub fn set_op(&mut self, op: bool) {
        self.op = op;
    }

    pub fn is_permission_set(&self, name: &str) -> bool {
        self.permissions.contains_key(&name.to_lowercase())
    }

    /// `hasPermission(name)`: the cached effective value, else the registered
    /// permission default, else the global default.
    pub fn has_permission(&self, registry: &dyn PermissionRegistry, name: &str) -> bool {
        let lname = name.to_lowercase();
        if let Some(info) = self.permissions.get(&lname) {
            return info.value();
        }
        match registry.get_permission(&lname) {
            Some(permission) => permission.default().value(self.op),
            None => Permission::DEFAULT_PERMISSION.value(self.op),
        }
    }

    /// `addAttachment(plugin, name, value)`.
    pub fn add_attachment(&mut self, plugin: &str, name: &str, value: bool) {
        let mut attachment = PermissionAttachment::new(plugin);
        attachment.set_permission(name, value);
        self.attachments.push(attachment);
    }

    /// `addAttachment(plugin)`: an empty attachment.
    pub fn add_empty_attachment(&mut self, plugin: &str) {
        self.attachments.push(PermissionAttachment::new(plugin));
    }

    /// `removeAttachment`: drop the attachment owned by `plugin`.
    pub fn remove_attachment(&mut self, plugin: &str) -> bool {
        let before = self.attachments.len();
        self.attachments
            .retain(|attachment| attachment.plugin() != plugin);
        self.attachments.len() != before
    }

    pub fn attachments(&self) -> &[PermissionAttachment] {
        &self.attachments
    }

    /// `recalculatePermissions`: rebuild the effective map from defaults and the
    /// attachment children, applying the invert rule and guarding cycles.
    pub fn recalculate_permissions(&mut self, registry: &dyn PermissionRegistry) {
        self.permissions.clear();
        for permission in registry.default_permissions(self.op) {
            let name = permission.name().to_lowercase();
            self.permissions.insert(
                name.clone(),
                PermissionAttachmentInfo {
                    permission: name,
                    attachment_owner: None,
                    value: true,
                },
            );
            let mut visited = HashSet::new();
            visited.insert(permission.name().to_lowercase());
            self.calculate_child_permissions(
                registry,
                permission.children(),
                false,
                None,
                &mut visited,
            );
        }
        let attachment_data: Vec<(Vec<(String, bool)>, Option<String>)> = self
            .attachments
            .iter()
            .map(|attachment| {
                (
                    attachment.permissions().to_vec(),
                    Some(attachment.plugin().to_string()),
                )
            })
            .collect();
        for (children, owner) in attachment_data {
            self.calculate_child_permissions(
                registry,
                &children,
                false,
                owner,
                &mut HashSet::new(),
            );
        }
    }

    fn calculate_child_permissions(
        &mut self,
        registry: &dyn PermissionRegistry,
        children: &[(String, bool)],
        invert: bool,
        attachment_owner: Option<String>,
        visited: &mut HashSet<String>,
    ) {
        for (name, entry_value) in children {
            let lname = name.to_lowercase();
            // Guard against cyclic child definitions.
            if !visited.insert(lname.clone()) {
                continue;
            }
            let value = *entry_value ^ invert;
            self.permissions.insert(
                lname.clone(),
                PermissionAttachmentInfo {
                    permission: lname.clone(),
                    attachment_owner: attachment_owner.clone(),
                    value,
                },
            );
            if let Some(child_permission) = registry.get_permission(&lname) {
                self.calculate_child_permissions(
                    registry,
                    child_permission.children(),
                    !value,
                    attachment_owner.clone(),
                    visited,
                );
            }
        }
    }

    /// `getEffectivePermissions`: the deduplicated effective records.
    pub fn effective_permissions(&self) -> Vec<PermissionAttachmentInfo> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut result = Vec::new();
        for info in self.permissions.values() {
            if seen.insert(info.permission().to_string()) {
                result.push(info.clone());
            }
        }
        result.sort_by(|a, b| a.permission().cmp(b.permission()));
        result
    }

    /// The default value of a permission name, matching the fallback path used
    /// by `hasPermission` when a permission is registered.
    pub fn default_for(&self, permission: &Permission) -> bool {
        permission.default().value(self.op)
    }
}
