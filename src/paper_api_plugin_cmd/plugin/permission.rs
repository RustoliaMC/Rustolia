use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PermissionDefault {
    True,
    False,
    #[default]
    Op,
    NotOp,
}

impl PermissionDefault {
    pub fn value(self, op: bool) -> bool {
        match self {
            Self::True => true,
            Self::False => false,
            Self::Op => op,
            Self::NotOp => !op,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Permission {
    pub name: String,
    pub description: String,
    pub default: PermissionDefault,
    pub children: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicatePermission(pub String);

impl std::fmt::Display for DuplicatePermission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "permission {} is already defined", self.0)
    }
}

impl std::error::Error for DuplicatePermission {}

pub trait PermissionManager {
    type Permissible: Ord + Clone;

    fn permission(&self, name: &str) -> Option<&Permission>;
    fn add_permission(&mut self, permission: Permission) -> Result<(), DuplicatePermission>;
    fn remove_permission(&mut self, name: &str) -> Option<Permission>;
    fn remove_permission_value(&mut self, permission: &Permission) -> Option<Permission> {
        self.remove_permission(&permission.name)
    }
    fn default_permissions(&self, op: bool) -> Vec<&Permission>;
    fn recalculate_permission_defaults(&mut self, permission: &Permission);
    fn subscribe_to_permission(&mut self, name: &str, permissible: Self::Permissible);
    fn unsubscribe_from_permission(&mut self, name: &str, permissible: &Self::Permissible);
    fn permission_subscriptions(&self, name: &str) -> BTreeSet<Self::Permissible>;
    fn subscribe_to_default_perms(&mut self, op: bool, permissible: Self::Permissible);
    fn unsubscribe_from_default_perms(&mut self, op: bool, permissible: &Self::Permissible);
    fn default_perm_subscriptions(&self, op: bool) -> BTreeSet<Self::Permissible>;
    fn permissions(&self) -> Vec<&Permission>;
    fn add_permissions(&mut self, permissions: Vec<Permission>) -> Result<(), DuplicatePermission> {
        for permission in permissions {
            self.add_permission(permission)?;
        }
        Ok(())
    }
    fn clear_permissions(&mut self);
}

pub struct Permissions<P> {
    permissions: BTreeMap<String, Permission>,
    subscriptions: BTreeMap<String, BTreeSet<P>>,
    defaults: [BTreeSet<P>; 2],
}

impl<P> Default for Permissions<P> {
    fn default() -> Self {
        Self {
            permissions: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            defaults: Default::default(),
        }
    }
}

impl<P: Clone + Ord> PermissionManager for Permissions<P> {
    type Permissible = P;

    fn permission(&self, name: &str) -> Option<&Permission> {
        self.permissions.get(&name.to_lowercase())
    }

    fn add_permission(&mut self, permission: Permission) -> Result<(), DuplicatePermission> {
        let name = permission.name.to_lowercase();
        match self.permissions.entry(name) {
            std::collections::btree_map::Entry::Occupied(entry) => {
                Err(DuplicatePermission(entry.key().clone()))
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(permission);
                Ok(())
            }
        }
    }

    fn remove_permission(&mut self, name: &str) -> Option<Permission> {
        self.permissions.remove(&name.to_lowercase())
    }

    fn default_permissions(&self, op: bool) -> Vec<&Permission> {
        self.permissions
            .values()
            .filter(|permission| permission.default.value(op))
            .collect()
    }

    fn recalculate_permission_defaults(&mut self, permission: &Permission) {
        if let Some(current) = self.permissions.get_mut(&permission.name.to_lowercase()) {
            current.default = permission.default;
        }
    }

    fn subscribe_to_permission(&mut self, name: &str, permissible: P) {
        self.subscriptions
            .entry(name.to_lowercase())
            .or_default()
            .insert(permissible);
    }

    fn unsubscribe_from_permission(&mut self, name: &str, permissible: &P) {
        if let std::collections::btree_map::Entry::Occupied(mut entry) =
            self.subscriptions.entry(name.to_lowercase())
        {
            entry.get_mut().remove(permissible);
            if entry.get().is_empty() {
                entry.remove();
            }
        }
    }

    fn permission_subscriptions(&self, name: &str) -> BTreeSet<P> {
        self.subscriptions
            .get(&name.to_lowercase())
            .cloned()
            .unwrap_or_default()
    }

    fn subscribe_to_default_perms(&mut self, op: bool, permissible: P) {
        self.defaults[usize::from(op)].insert(permissible);
    }

    fn unsubscribe_from_default_perms(&mut self, op: bool, permissible: &P) {
        self.defaults[usize::from(op)].remove(permissible);
    }

    fn default_perm_subscriptions(&self, op: bool) -> BTreeSet<P> {
        self.defaults[usize::from(op)].clone()
    }

    fn permissions(&self) -> Vec<&Permission> {
        self.permissions.values().collect()
    }

    fn clear_permissions(&mut self) {
        self.permissions.clear();
    }
}
