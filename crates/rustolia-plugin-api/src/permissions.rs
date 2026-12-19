// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, commands::CommandSender};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PermissionDefault {
    Everyone,
    #[default]
    Op,
    NonOp,
    Nobody,
}
impl PermissionDefault {
    pub fn value(self, op: bool) -> bool {
        match self {
            Self::Everyone => true,
            Self::Op => op,
            Self::NonOp => !op,
            Self::Nobody => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Permission {
    pub name: String,
    pub description: String,
    pub default: PermissionDefault,
    pub children: BTreeMap<String, bool>,
}
impl Permission {
    pub fn new(name: impl Into<String>, default: PermissionDefault) -> Self {
        Self {
            name: name.into().to_ascii_lowercase(),
            default,
            ..Self::default()
        }
    }
    pub fn child(mut self, name: &str, value: bool) -> Self {
        self.children.insert(name.to_ascii_lowercase(), value);
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct PermissionAttachment {
    pub plugin: String,
    pub permissions: BTreeMap<String, bool>,
}
impl PermissionAttachment {
    pub fn new(plugin: impl Into<String>) -> Self {
        Self {
            plugin: plugin.into(),
            ..Self::default()
        }
    }
    pub fn set_permission(&mut self, name: &str, value: bool) {
        self.permissions.insert(name.to_ascii_lowercase(), value);
    }
    pub fn unset_permission(&mut self, name: &str) -> Option<bool> {
        self.permissions.remove(&name.to_ascii_lowercase())
    }
}

pub trait Permissible {
    fn has_permission(&self, node: &str) -> bool;
    fn is_permission_set(&self, node: &str) -> bool;
    fn add_attachment(&mut self, attachment: PermissionAttachment) -> Result<u64>;
    fn remove_attachment(&mut self, id: u64) -> bool;
    fn recalculate_permissions(&mut self);
    fn effective_permissions(&self) -> &BTreeMap<String, bool>;
}

/// A subject's defaults and attachments. Later attachments take precedence.
/// A negative parent inverts each child edge. Cycles terminate at the first
/// node already visited in that traversal.
#[derive(Default)]
pub struct PermissibleBase {
    op: bool,
    definitions: BTreeMap<String, Permission>,
    next: u64,
    attachments: BTreeMap<u64, PermissionAttachment>,
    effective: BTreeMap<String, bool>,
}
impl PermissibleBase {
    pub fn new(op: bool) -> Self {
        Self {
            op,
            ..Self::default()
        }
    }
    pub fn set_op(&mut self, op: bool) {
        if self.op != op {
            self.op = op;
            self.recalculate_permissions();
        }
    }
    pub fn register(&mut self, mut permission: Permission) {
        permission.name.make_ascii_lowercase();
        self.definitions.insert(permission.name.clone(), permission);
        self.recalculate_permissions();
    }
    pub fn set_attachment_permission(
        &mut self,
        id: u64,
        name: &str,
        value: Option<bool>,
    ) -> Result {
        let attachment = self
            .attachments
            .get_mut(&id)
            .ok_or("unknown permission attachment")?;
        if let Some(value) = value {
            attachment.set_permission(name, value);
        } else {
            attachment.unset_permission(name);
        }
        self.recalculate_permissions();
        Ok(())
    }
    fn lookup(&self, node: &str) -> Option<bool> {
        let node = node.to_ascii_lowercase();
        self.effective
            .get(&node)
            .or_else(|| {
                node.rmatch_indices('.')
                    .find_map(|(i, _)| self.effective.get(&format!("{}.*", &node[..i])))
            })
            .or_else(|| self.effective.get("*"))
            .copied()
    }
}
impl Permissible for PermissibleBase {
    fn has_permission(&self, node: &str) -> bool {
        self.lookup(node).unwrap_or(self.op)
    }
    fn is_permission_set(&self, node: &str) -> bool {
        self.lookup(node).is_some()
    }
    fn add_attachment(&mut self, mut attachment: PermissionAttachment) -> Result<u64> {
        self.next = self
            .next
            .checked_add(1)
            .ok_or("permission attachment IDs exhausted")?;
        attachment.permissions = attachment
            .permissions
            .into_iter()
            .map(|(n, v)| (n.to_ascii_lowercase(), v))
            .collect();
        self.attachments.insert(self.next, attachment);
        self.recalculate_permissions();
        Ok(self.next)
    }
    fn remove_attachment(&mut self, id: u64) -> bool {
        if self.attachments.remove(&id).is_none() {
            return false;
        }
        self.recalculate_permissions();
        true
    }
    fn recalculate_permissions(&mut self) {
        self.effective.clear();
        let defaults = self
            .definitions
            .iter()
            .map(|(name, p)| (name.clone(), p.default.value(self.op)));
        self.effective.extend(defaults);
        let roots = self
            .definitions
            .iter()
            .filter(|(_, p)| p.default.value(self.op))
            .map(|(n, _)| (n, true))
            .chain(
                self.attachments
                    .values()
                    .flat_map(|a| a.permissions.iter().map(|(name, v)| (name, *v))),
            );
        for (root, value) in roots {
            let mut seen = BTreeSet::new();
            let mut stack = vec![(root.clone(), value)];
            while let Some((name, value)) = stack.pop() {
                if !seen.insert(name.clone()) {
                    continue;
                }
                if let Some(p) = self.definitions.get(&name) {
                    stack.extend(
                        p.children.iter().map(|(child, positive)| {
                            (child.to_ascii_lowercase(), *positive == value)
                        }),
                    );
                }
                self.effective.insert(name, value);
            }
        }
    }
    fn effective_permissions(&self) -> &BTreeMap<String, bool> {
        &self.effective
    }
}

impl CommandSender {
    pub fn has_permission(&self, ctx: &PluginContext, node: &str) -> bool {
        match self {
            Self::Console => true,
            Self::Player(id) | Self::Entity(id) => ctx.0.has_permission(*id, node),
            Self::CommandBlock(..) | Self::Custom(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_children_cycles_and_attachment_order() {
        let mut subject = PermissibleBase::new(false);
        subject.register(Permission::new("edit.*", PermissionDefault::Op));
        subject.register(Permission::new("parent", PermissionDefault::NonOp).child("child", false));
        subject.register(Permission::new("child", PermissionDefault::Nobody).child("parent", true));
        assert!(subject.has_permission("PARENT"));
        assert!(!subject.has_permission("child"));
        assert!(!subject.has_permission("edit.tree"));
        assert!(!subject.is_permission_set("missing"));
        let mut a = PermissionAttachment::new("a");
        a.set_permission("PARENT", false);
        let first = subject.add_attachment(a).unwrap();
        assert!(subject.has_permission("CHILD"));
        let second = subject
            .add_attachment(PermissionAttachment::new("b"))
            .unwrap();
        subject
            .set_attachment_permission(second, "child", Some(false))
            .unwrap();
        assert!(!subject.has_permission("child"));
        assert!(subject.remove_attachment(second));
        assert!(!subject.remove_attachment(second));
        assert!(subject.effective_permissions()["child"]);
        subject.remove_attachment(first);
        subject.set_op(true);
        assert!(subject.has_permission("edit.tree"));
        assert!(!subject.has_permission("parent"));
    }
}
