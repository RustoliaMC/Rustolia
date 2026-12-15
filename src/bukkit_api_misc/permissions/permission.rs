//! `org.bukkit.permissions.Permission` and `PermissionAttachment`.

use super::default::PermissionDefault;

/// A registered permission (`org.bukkit.permissions.Permission`).
///
/// The Paper default permission is `OP`, matching `Permission.DEFAULT_PERMISSION`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Permission {
    name: String,
    description: String,
    default: PermissionDefault,
    /// Ordered child map `(child-name, value)`.
    children: Vec<(String, bool)>,
}

impl Permission {
    /// A permission with the given name and the default `OP` value.
    pub fn new(name: &str) -> Self {
        Permission {
            name: name.to_string(),
            description: String::new(),
            default: PermissionDefault::Op,
            children: Vec::new(),
        }
    }

    /// The default permission value, matching `Permission.DEFAULT_PERMISSION`.
    pub const DEFAULT_PERMISSION: PermissionDefault = PermissionDefault::Op;

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn set_description(&mut self, description: &str) {
        self.description = description.to_string();
    }

    pub fn default(&self) -> PermissionDefault {
        self.default
    }

    pub fn set_default(&mut self, value: PermissionDefault) {
        self.default = value;
    }

    pub fn children(&self) -> &[(String, bool)] {
        &self.children
    }

    /// `addChild`: add or replace a child permission value.
    pub fn add_child(&mut self, child: &str, value: bool) {
        match self.children.iter_mut().find(|(name, _)| name == child) {
            Some(entry) => entry.1 = value,
            None => self.children.push((child.to_string(), value)),
        }
    }
}

/// A bundle of permission overrides owned by a plugin (`PermissionAttachment`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionAttachment {
    plugin: String,
    permissions: Vec<(String, bool)>,
}

impl PermissionAttachment {
    /// An attachment owned by `plugin` with no permissions yet.
    pub fn new(plugin: &str) -> Self {
        PermissionAttachment {
            plugin: plugin.to_string(),
            permissions: Vec::new(),
        }
    }

    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// The stored permission map with names lower-cased, matching Java.
    pub fn permissions(&self) -> &[(String, bool)] {
        &self.permissions
    }

    /// `setPermission`: store `name` (lower-cased) with `value`.
    pub fn set_permission(&mut self, name: &str, value: bool) {
        let name = name.to_lowercase();
        match self.permissions.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = value,
            None => self.permissions.push((name, value)),
        }
    }

    /// `unsetPermission`: drop `name` (lower-cased).
    pub fn unset_permission(&mut self, name: &str) {
        let name = name.to_lowercase();
        self.permissions.retain(|(n, _)| *n != name);
    }
}
