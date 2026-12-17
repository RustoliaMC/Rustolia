// SPDX-License-Identifier: GPL-3.0-only
use crate::{HostBridge, text::Component};
pub struct Server<'a>(pub &'a dyn HostBridge);
impl Server<'_> {
    pub fn broadcast(&self, message: Component) {
        self.0.broadcast(message)
    }
    pub fn info(&self, message: &str) {
        self.0.log(message)
    }
}
