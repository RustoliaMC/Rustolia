//! `org.bukkit.permissions.PermissionDefault`.

/// The default value of a permission when it is not explicitly set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionDefault {
    /// Always granted.
    True,
    /// Never granted.
    False,
    /// Granted to operators.
    Op,
    /// Granted to non-operators.
    NotOp,
}

impl PermissionDefault {
    /// Whether this default grants the permission to an operator (`op`).
    pub const fn value(self, op: bool) -> bool {
        match self {
            PermissionDefault::True => true,
            PermissionDefault::False => false,
            PermissionDefault::Op => op,
            PermissionDefault::NotOp => !op,
        }
    }

    /// `getByName`: resolve a default from a name, stripping non `[a-z!]`
    /// characters and lower-casing, as Paper does.
    pub fn by_name(name: &str) -> Option<PermissionDefault> {
        let key: String = name
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_lowercase() || *c == '!')
            .collect();
        match key.as_str() {
            "true" => Some(PermissionDefault::True),
            "false" => Some(PermissionDefault::False),
            "op" | "isop" | "operator" | "isoperator" | "admin" | "isadmin" => {
                Some(PermissionDefault::Op)
            }
            "!op" | "notop" | "!operator" | "notoperator" | "!admin" | "notadmin" => {
                Some(PermissionDefault::NotOp)
            }
            _ => None,
        }
    }

    /// The primary name (`toString`) for this default.
    pub const fn name(self) -> &'static str {
        match self {
            PermissionDefault::True => "true",
            PermissionDefault::False => "false",
            PermissionDefault::Op => "op",
            PermissionDefault::NotOp => "!op",
        }
    }
}
