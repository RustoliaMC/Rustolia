//! Permission definitions, defaults, subscriptions and attachment inheritance.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::Value;

use super::metadata::{MetadataError, scalar, string};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PermissionDefault {
    True,
    False,
    #[default]
    Op,
    NotOp,
}

impl PermissionDefault {
    pub fn by_name(name: &str) -> Option<Self> {
        let name: String = name
            .to_ascii_lowercase()
            .chars()
            .filter(|ch| ch.is_ascii_lowercase() || *ch == '!')
            .collect();
        match name.as_str() {
            "true" => Some(Self::True),
            "false" => Some(Self::False),
            "op" | "isop" | "operator" | "isoperator" | "admin" | "isadmin" => Some(Self::Op),
            "!op" | "notop" | "!operator" | "notoperator" | "!admin" | "notadmin" => {
                Some(Self::NotOp)
            }
            _ => None,
        }
    }

    pub fn value(self, operator: bool) -> bool {
        match self {
            Self::True => true,
            Self::False => false,
            Self::Op => operator,
            Self::NotOp => !operator,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Permission {
    pub name: String,
    pub description: String,
    pub default: PermissionDefault,
    pub children: Vec<(String, bool)>,
}

impl Permission {
    pub(crate) fn read(
        name: &str,
        value: &Value,
        inherited: PermissionDefault,
        output: &mut Vec<Self>,
    ) -> Result<(), MetadataError> {
        let invalid = |detail| MetadataError::field(format!("permissions.{name}"), detail);
        let map = value
            .as_object()
            .ok_or_else(|| invalid("expected a permission mapping"))?;
        let default = match string(map, "default")? {
            Some(default) => {
                PermissionDefault::by_name(&default).ok_or_else(|| invalid("unknown default"))?
            }
            None => inherited,
        };
        let mut children = Vec::new();
        match map.get("children") {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                for name in list.iter().filter_map(scalar) {
                    if !children.iter().any(|(child, _)| child == &name) {
                        children.push((name, true));
                    }
                }
            }
            Some(Value::Object(map)) => {
                for (child, value) in map {
                    let grant = match value {
                        Value::Bool(grant) => *grant,
                        Value::Object(_) => {
                            Self::read(child, value, default, output)?;
                            true
                        }
                        _ => return Err(invalid("expected a boolean or nested child permission")),
                    };
                    children.push((child.clone(), grant));
                }
            }
            _ => return Err(invalid("expected children as a list or mapping")),
        }
        output.push(Self {
            name: name.to_owned(),
            description: string(map, "description")?.unwrap_or_default(),
            default,
            children,
        });
        Ok(())
    }
}

/// A host-owned permissible identity.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PermissibleHandle(pub u64);

pub type PermissionAttachment = Vec<(String, bool)>;

#[derive(Debug, Default)]
pub struct PermissionManager {
    permissions: BTreeMap<String, Permission>,
    defaults: [Vec<Permission>; 2],
    subscriptions: BTreeMap<String, BTreeSet<PermissibleHandle>>,
    default_subscriptions: [BTreeSet<PermissibleHandle>; 2],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicatePermission(pub String);

impl std::fmt::Display for DuplicatePermission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "permission {} is already defined", self.0)
    }
}
impl std::error::Error for DuplicatePermission {}

impl PermissionManager {
    pub fn get(&self, name: &str) -> Option<&Permission> {
        self.permissions.get(&name.to_lowercase())
    }

    pub fn permissions(&self) -> impl Iterator<Item = &Permission> {
        self.permissions.values()
    }

    /// Returns the permissibles Paper would notify outside the manager lock.
    pub fn add(
        &mut self,
        permission: Permission,
    ) -> Result<BTreeSet<PermissibleHandle>, DuplicatePermission> {
        self.insert(permission, true)
    }

    /// Bulk registration visits both default sets before marking subscribers dirty.
    pub fn add_all(
        &mut self,
        permissions: impl IntoIterator<Item = Permission>,
    ) -> Result<BTreeSet<PermissibleHandle>, DuplicatePermission> {
        let permissions: Vec<_> = permissions.into_iter().collect();
        let mut names = HashSet::new();
        for permission in &permissions {
            let name = permission.name.to_lowercase();
            if self.permissions.contains_key(&name) || !names.insert(name.clone()) {
                return Err(DuplicatePermission(name));
            }
        }
        for permission in permissions {
            self.insert(permission, false)?;
        }
        Ok(self.default_subscriptions[0]
            .union(&self.default_subscriptions[1])
            .copied()
            .collect())
    }

    fn insert(
        &mut self,
        permission: Permission,
        notify: bool,
    ) -> Result<BTreeSet<PermissibleHandle>, DuplicatePermission> {
        let name = permission.name.to_lowercase();
        if self.permissions.contains_key(&name) {
            return Err(DuplicatePermission(name));
        }
        let dirty = self.index_default(&permission, notify);
        self.permissions.insert(name, permission);
        Ok(dirty)
    }

    fn index_default(
        &mut self,
        permission: &Permission,
        notify: bool,
    ) -> BTreeSet<PermissibleHandle> {
        for operator in [true, false] {
            let index = usize::from(operator);
            if permission.default.value(operator) {
                self.defaults[index].push(permission.clone());
                // The pinned immediate notification path returns after the first match.
                if notify {
                    return self.default_subscriptions[index].clone();
                }
            }
        }
        BTreeSet::new()
    }

    pub fn defaults(&self, operator: bool) -> &[Permission] {
        &self.defaults[usize::from(operator)]
    }

    pub fn update_default(
        &mut self,
        name: &str,
        default: PermissionDefault,
    ) -> BTreeSet<PermissibleHandle> {
        let Some(permission) = self.permissions.get_mut(&name.to_lowercase()) else {
            return BTreeSet::new();
        };
        let previous = permission.clone();
        permission.default = default;
        let permission = permission.clone();
        self.defaults
            .iter_mut()
            .for_each(|set| set.retain(|entry| entry != &previous));
        self.index_default(&permission, true)
    }

    /// Paper removes the lookup entry. Its default sets are cleared separately.
    pub fn remove(&mut self, name: &str) -> Option<Permission> {
        self.permissions.remove(&name.to_lowercase())
    }

    pub fn clear(&mut self) {
        self.permissions.clear();
        self.defaults.iter_mut().for_each(Vec::clear);
    }

    pub fn subscribe(&mut self, name: &str, who: PermissibleHandle) {
        self.subscriptions
            .entry(name.to_lowercase())
            .or_default()
            .insert(who);
    }

    pub fn unsubscribe(&mut self, name: &str, who: PermissibleHandle) {
        let name = name.to_lowercase();
        if let Some(set) = self.subscriptions.get_mut(&name) {
            set.remove(&who);
            if set.is_empty() {
                self.subscriptions.remove(&name);
            }
        }
    }

    pub fn subscribers(&self, name: &str) -> impl Iterator<Item = PermissibleHandle> + '_ {
        self.subscriptions
            .get(&name.to_lowercase())
            .into_iter()
            .flatten()
            .copied()
    }

    pub fn subscribe_to_defaults(&mut self, operator: bool, who: PermissibleHandle) {
        self.default_subscriptions[usize::from(operator)].insert(who);
    }

    pub fn unsubscribe_from_defaults(&mut self, operator: bool, who: PermissibleHandle) {
        self.default_subscriptions[usize::from(operator)].remove(&who);
    }

    pub fn default_subscribers(&self, operator: bool) -> &BTreeSet<PermissibleHandle> {
        &self.default_subscriptions[usize::from(operator)]
    }

    pub fn effective(
        &self,
        operator: bool,
        attachments: &[PermissionAttachment],
    ) -> BTreeMap<String, bool> {
        let mut values = BTreeMap::new();
        for permission in self.defaults(operator) {
            let name = permission.name.to_lowercase();
            values.insert(name.clone(), true);
            self.apply_children(&permission.children, &mut values, Some(name));
        }
        for attachment in attachments {
            self.apply_children(attachment, &mut values, None);
        }
        values
    }

    /// Rebuild the permissible's effective grants and refresh its subscriptions.
    pub fn recalculate(
        &mut self,
        who: PermissibleHandle,
        operator: bool,
        attachments: &[PermissionAttachment],
    ) -> BTreeMap<String, bool> {
        let effective = self.effective(operator, attachments);
        self.detach(who);
        self.subscribe_to_defaults(operator, who);
        for name in effective.keys() {
            self.subscribe(name, who);
        }
        effective
    }

    pub fn detach(&mut self, who: PermissibleHandle) {
        self.subscriptions.retain(|_, set| {
            set.remove(&who);
            !set.is_empty()
        });
        self.unsubscribe_from_defaults(false, who);
        self.unsubscribe_from_defaults(true, who);
    }

    pub fn has_permission(
        &self,
        effective: &BTreeMap<String, bool>,
        name: &str,
        operator: bool,
    ) -> bool {
        effective
            .get(&name.to_lowercase())
            .copied()
            .unwrap_or_else(|| {
                self.get(name)
                    .map_or(PermissionDefault::Op, |permission| permission.default)
                    .value(operator)
            })
    }

    fn apply_children(
        &self,
        children: &[(String, bool)],
        values: &mut BTreeMap<String, bool>,
        root: Option<String>,
    ) {
        enum Visit<'a> {
            Enter(&'a str, bool),
            Exit(String),
        }
        let mut branch: HashSet<_> = root.into_iter().collect();
        let mut stack: Vec<_> = children
            .iter()
            .rev()
            .map(|(name, grant)| Visit::Enter(name, *grant))
            .collect();
        while let Some(visit) = stack.pop() {
            match visit {
                Visit::Enter(name, value) => {
                    let key = name.to_lowercase();
                    if !branch.insert(key.clone()) {
                        continue;
                    }
                    values.insert(key.clone(), value);
                    stack.push(Visit::Exit(key));
                    if let Some(permission) = self.get(name) {
                        stack.extend(
                            permission
                                .children
                                .iter()
                                .rev()
                                .map(|(child, grant)| Visit::Enter(child, *grant ^ !value)),
                        );
                    }
                }
                Visit::Exit(name) => {
                    branch.remove(&name);
                }
            }
        }
    }
}
