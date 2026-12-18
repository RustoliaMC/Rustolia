// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, commands::CommandSender};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionDefault {
    Everyone,
    Op,
    NonOp,
    Nobody,
}
impl CommandSender {
    pub fn has_permission(&self, ctx: &PluginContext, node: &str) -> bool {
        match self {
            Self::Console => true,
            Self::Player(id) => ctx.0.has_permission(*id, node),
        }
    }
}
