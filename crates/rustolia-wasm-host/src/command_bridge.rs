// SPDX-License-Identifier: GPL-3.0-only
//! The backend resolves the registered tree and checks permissions before dispatch.
use crate::{ServerBackend, abi::command::Invocation, lifecycle::Instance};
use wasmtime::Result;
impl<B: ServerBackend> Instance<B> {
    pub fn command(&mut self, handler: u64, input: &Invocation) -> Result<bool> {
        self.dispatch(|g, s| g.call_handle_command(s, handler, input))
    }
    pub fn tab_complete(&mut self, handler: u64, input: &Invocation) -> Result<Vec<String>> {
        self.dispatch(|g, s| g.call_handle_tab_complete(s, handler, input))
    }
}
