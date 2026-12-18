use super::Uuid;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorError {
    FixedStatus,
}

#[derive(Clone, Debug, Default)]
pub struct PermissionAttachment {
    pub values: BTreeMap<String, bool>,
    pub expires_at: Option<u64>,
}

#[derive(Default)]
pub struct ServerCommandSender {
    pub name: String,
    pub operator: bool,
    pub defaults: BTreeMap<String, bool>,
    pub attachments: BTreeMap<u64, PermissionAttachment>,
    pub messages: Vec<String>,
}
impl ServerCommandSender {
    pub fn permission(&self, name: &str, tick: u64) -> Option<bool> {
        let name = name.to_ascii_lowercase();
        self.attachments
            .values()
            .rev()
            .filter(|a| a.expires_at.is_none_or(|end| end > tick))
            .find_map(|a| a.values.get(&name).copied())
            .or_else(|| self.defaults.get(&name).copied())
    }
    pub fn expire_attachments(&mut self, tick: u64) {
        self.attachments
            .retain(|_, a| a.expires_at.is_none_or(|end| end > tick));
    }
}

pub trait CommandSender {
    fn name(&self) -> &str;
    fn send_message(&mut self, sender: Option<Uuid>, message: &str);
    fn is_op(&self) -> bool;
    fn set_op(&mut self, op: bool) -> Result<(), OperatorError>;
    fn has_permission(&self, name: &str, tick: u64) -> bool;

    fn send_messages(&mut self, sender: Option<Uuid>, messages: &[&str]) {
        for message in messages {
            self.send_message(sender, message);
        }
    }
}

impl CommandSender for ServerCommandSender {
    fn name(&self) -> &str {
        &self.name
    }
    fn send_message(&mut self, _: Option<Uuid>, message: &str) {
        self.messages.push(message.into());
    }
    fn is_op(&self) -> bool {
        self.operator
    }
    fn set_op(&mut self, op: bool) -> Result<(), OperatorError> {
        self.operator = op;
        Ok(())
    }
    fn has_permission(&self, name: &str, tick: u64) -> bool {
        self.permission(name, tick).unwrap_or(false)
    }
}

pub struct CraftBlockCommandSender<S> {
    pub source_stack: S,
    pub world: Uuid,
    pub coordinates: [i32; 3],
    pub display_name: String,
    pub permissions: Arc<Mutex<ServerCommandSender>>,
    pub messages: Vec<String>,
}

impl<S> CommandSender for CraftBlockCommandSender<S> {
    fn name(&self) -> &str {
        &self.display_name
    }
    fn send_message(&mut self, _: Option<Uuid>, message: &str) {
        self.messages.extend(message.split('\n').map(str::to_owned));
    }
    fn is_op(&self) -> bool {
        true
    }
    fn set_op(&mut self, _: bool) -> Result<(), OperatorError> {
        Err(OperatorError::FixedStatus)
    }
    fn has_permission(&self, name: &str, tick: u64) -> bool {
        self.permissions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .has_permission(name, tick)
    }
}

pub struct CraftRemoteConsoleCommandSender {
    pub address: SocketAddr,
    pub has_all_permissions: bool,
    pub permissions: ServerCommandSender,
}

impl CommandSender for CraftRemoteConsoleCommandSender {
    fn name(&self) -> &str {
        "Rcon"
    }
    fn send_message(&mut self, sender: Option<Uuid>, message: &str) {
        self.permissions
            .send_message(sender, &format!("{message}\n"));
    }
    fn is_op(&self) -> bool {
        true
    }
    fn set_op(&mut self, _: bool) -> Result<(), OperatorError> {
        Err(OperatorError::FixedStatus)
    }
    fn has_permission(&self, name: &str, tick: u64) -> bool {
        self.has_all_permissions || self.permissions.has_permission(name, tick)
    }
}

pub struct ProxiedNativeCommandSender<'a, S> {
    pub handle: S,
    pub caller: &'a mut dyn CommandSender,
    pub callee: &'a dyn CommandSender,
}

impl<S> CommandSender for ProxiedNativeCommandSender<'_, S> {
    fn name(&self) -> &str {
        self.callee.name()
    }
    fn send_message(&mut self, sender: Option<Uuid>, message: &str) {
        self.caller.send_message(sender, message);
    }
    fn is_op(&self) -> bool {
        self.caller.is_op()
    }
    fn set_op(&mut self, op: bool) -> Result<(), OperatorError> {
        self.caller.set_op(op)
    }
    fn has_permission(&self, name: &str, tick: u64) -> bool {
        self.caller.has_permission(name, tick)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub suggestion: String,
    pub tooltip: Option<String>,
}

impl From<String> for Completion {
    fn from(suggestion: String) -> Self {
        Self {
            suggestion,
            tooltip: None,
        }
    }
}

pub enum AsyncCompletion {
    Cancelled,
    Unhandled,
    Handled(Vec<Completion>),
}

pub trait CompletionHost {
    fn async_event(&mut self, buffer: &str) -> AsyncCompletion;
    fn has_sync_listeners(&self) -> bool;
    fn command_map(&mut self, buffer: &str) -> Vec<String>;
    fn sync_event(&mut self, buffer: &str, offers: Vec<String>) -> Option<Vec<String>>;
    fn brigadier(&mut self, line: &str, existing: Vec<Completion>) -> Vec<Completion>;
}

pub struct ConsoleCommandCompleter;
impl ConsoleCommandCompleter {
    pub fn complete(host: &mut impl CompletionHost, line: &str) -> Vec<Completion> {
        let buffer = format!("/{line}");
        let existing = match host.async_event(&buffer) {
            AsyncCompletion::Cancelled => Vec::new(),
            AsyncCompletion::Unhandled => {
                let offers = host.command_map(&buffer);
                host.sync_event(&buffer, offers)
                    .unwrap_or_default()
                    .into_iter()
                    .map(Completion::from)
                    .collect()
            }
            AsyncCompletion::Handled(mut entries) => {
                if host.has_sync_listeners() {
                    let offers = entries
                        .iter()
                        .map(|entry| entry.suggestion.clone())
                        .collect();
                    let suggestions = host.sync_event(&buffer, offers).unwrap_or_default();
                    entries.retain(|entry| suggestions.contains(&entry.suggestion));
                    for suggestion in suggestions {
                        if !entries.iter().any(|entry| entry.suggestion == suggestion) {
                            entries.push(Completion::from(suggestion));
                        }
                    }
                }
                entries
            }
        };
        host.brigadier(line, existing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_uses_callee_name_and_caller_message_sink_and_permissions() {
        let mut caller = ServerCommandSender {
            name: "Caller".into(),
            ..Default::default()
        };
        let callee = ServerCommandSender {
            name: "Callee".into(),
            ..Default::default()
        };
        caller.defaults.insert("use.command".into(), true);
        let mut proxy = ProxiedNativeCommandSender {
            handle: (),
            caller: &mut caller,
            callee: &callee,
        };
        assert_eq!(proxy.name(), "Callee");
        assert!(proxy.has_permission("USE.COMMAND", 0));
        proxy.send_message(Some(1), "done");
        assert_eq!(caller.messages, ["done"]);
    }

    #[test]
    fn rcon_preserves_newlines_and_operator_status() {
        let mut sender = CraftRemoteConsoleCommandSender {
            address: "127.0.0.1:25575".parse().unwrap(),
            has_all_permissions: true,
            permissions: ServerCommandSender::default(),
        };
        sender.send_messages(None, &["first", "second"]);
        assert_eq!(sender.permissions.messages, ["first\n", "second\n"]);
        assert_eq!(sender.set_op(false), Err(OperatorError::FixedStatus));
        assert!(sender.has_permission("anything", 0));
    }
}
