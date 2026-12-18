//! Permission registration and Bukkit's built-in permission tree.

use std::collections::BTreeMap;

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
            .to_lowercase()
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

    pub const fn value(self, operator: bool) -> bool {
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
    pub children: BTreeMap<String, bool>,
}

impl Permission {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        default: PermissionDefault,
    ) -> Self {
        Self {
            name: name.into().to_lowercase(),
            description: description.into(),
            default,
            children: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct DefaultPermissions(BTreeMap<String, Permission>);

impl DefaultPermissions {
    pub fn get(&self, name: &str) -> Option<&Permission> {
        self.0.get(&name.to_lowercase())
    }
    pub fn iter(&self) -> impl Iterator<Item = &Permission> {
        self.0.values()
    }
    pub fn remove(&mut self, name: &str) -> Option<Permission> {
        self.0.remove(&name.to_lowercase())
    }

    pub fn register(&mut self, mut permission: Permission, parent: Option<&str>) -> &Permission {
        permission.name = permission.name.to_lowercase();
        let name = permission.name.clone();
        if let Some(parent) = parent.and_then(|parent| self.0.get_mut(&parent.to_lowercase())) {
            parent.children.insert(name.clone(), true);
        }
        self.0.entry(name).or_insert(permission)
    }

    pub fn register_core_permissions(&mut self) {
        self.register(
            Permission::new(
                "craftbukkit",
                "Gives the user the ability to use all CraftBukkit utilities and commands",
                PermissionDefault::Op,
            ),
            None,
        );
        CommandPermissions::register(self, "craftbukkit");
        BroadcastPermissions::register(self, "craftbukkit");
    }
}

pub struct BroadcastPermissions;

impl BroadcastPermissions {
    pub fn register(permissions: &mut DefaultPermissions, parent: &str) {
        use PermissionDefault::{Op, True};
        permissions.register(
            Permission::new(
                "bukkit.broadcast",
                "Allows the user to receive all broadcast messages",
                Op,
            ),
            Some(parent),
        );
        for (name, description, default) in [
            (
                "bukkit.broadcast.admin",
                "Allows the user to receive administrative broadcasts",
                Op,
            ),
            (
                "bukkit.broadcast.user",
                "Allows the user to receive user broadcasts",
                True,
            ),
        ] {
            permissions.register(
                Permission::new(name, description, default),
                Some("bukkit.broadcast"),
            );
        }
    }
}

pub struct CommandPermissions;

impl CommandPermissions {
    pub fn register(permissions: &mut DefaultPermissions, parent: &str) {
        use PermissionDefault::{Op, True};
        permissions.register(
            Permission::new(
                "bukkit.command",
                "Gives the user the ability to use all CraftBukkit commands",
                Op,
            ),
            Some(parent),
        );
        for (name, description, default) in [
            (
                "bukkit.command.help",
                "Allows the user to view the vanilla help menu",
                True,
            ),
            (
                "bukkit.command.plugins",
                "Allows the user to view the list of plugins running on this server",
                True,
            ),
            (
                "bukkit.command.reload",
                "Allows the user to reload the server settings",
                Op,
            ),
            (
                "bukkit.command.version",
                "Allows the user to view the version of the server",
                True,
            ),
        ] {
            permissions.register(
                Permission::new(name, description, default),
                Some("bukkit.command"),
            );
        }
    }
}
